//! ruix-acme against Pebble (Let's Encrypt's test CA), with stand-ins for
//! Cloudflare's API and for DNS in this process, then the certificate it
//! obtains served by ruix-proxy. Needs Pebble: set RUIX_PEBBLE to the
//! output of scheme/packages/pebble.scm (skipped otherwise).

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::{SocketAddr, TcpListener as StdListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, UdpSocket};

/// TXT records by ID: (name, value).
type Records = Arc<Mutex<BTreeMap<String, (String, String)>>>;

const TOKEN: &str = "test-token";

fn json_response(status: StatusCode, value: Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(value.to_string())));
    *response.status_mut() = status;
    response
}

/// Cloudflare's API, for the zone app.test.
async fn cloudflare(
    request: Request<Incoming>,
    records: Records,
    next: Arc<Mutex<u32>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let authorized = request
        .headers()
        .get("authorization")
        .is_some_and(|v| v == &format!("Bearer {TOKEN}"));
    if !authorized {
        return Ok(json_response(
            StatusCode::FORBIDDEN,
            json!({"success": false, "errors": [{"message": "bad token"}]}),
        ));
    }
    let path = request.uri().path().to_owned();
    let query = request.uri().query().unwrap_or("").to_owned();
    let method = request.method().clone();
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let ok =
        |result: Value| json_response(StatusCode::OK, json!({"success": true, "result": result}));
    Ok(match (method.as_str(), path.as_str()) {
        ("GET", "/client/v4/zones") => {
            if query == "name=app.test" {
                ok(json!([{"id": "zone1", "name": "app.test"}]))
            } else {
                ok(json!([]))
            }
        }
        ("POST", "/client/v4/zones/zone1/dns_records") => {
            let record: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(record["type"], "TXT");
            let mut n = next.lock().unwrap();
            *n += 1;
            let id = format!("rec{n}");
            records.lock().unwrap().insert(
                id.clone(),
                (
                    record["name"].as_str().unwrap().to_owned(),
                    record["content"].as_str().unwrap().to_owned(),
                ),
            );
            ok(json!({"id": id}))
        }
        ("DELETE", p) if p.starts_with("/client/v4/zones/zone1/dns_records/") => {
            let id = p.rsplit('/').next().unwrap();
            records.lock().unwrap().remove(id);
            ok(json!({"id": id}))
        }
        _ => json_response(
            StatusCode::NOT_FOUND,
            json!({"success": false, "errors": []}),
        ),
    })
}

/// DNS: TXT answers from the records Cloudflare holds.
fn answer(query: &[u8], records: &Records) -> Option<Vec<u8>> {
    let end = ruix_acme::dns::skip_name(query, 12)?;
    let mut name = Vec::new();
    let mut at = 12;
    while query[at] != 0 {
        let len = query[at] as usize;
        name.push(String::from_utf8_lossy(query.get(at + 1..at + 1 + len)?).to_lowercase());
        at += 1 + len;
    }
    let name = name.join(".");
    let qtype = u16::from_be_bytes([*query.get(end)?, *query.get(end + 1)?]);
    let answers: Vec<String> = if qtype == 16 {
        records
            .lock()
            .unwrap()
            .values()
            .filter(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .collect()
    } else {
        Vec::new()
    };
    let mut reply = query.get(..end + 4)?.to_vec();
    reply[2] = 0x81;
    reply[3] = 0x80;
    reply[6..8].copy_from_slice(&(answers.len() as u16).to_be_bytes());
    reply[8..12].fill(0);
    for value in answers {
        reply.extend_from_slice(&[0xc0, 12, 0, 16, 0, 1, 0, 0, 0, 60]);
        reply.extend_from_slice(&((value.len() + 1) as u16).to_be_bytes());
        reply.push(value.len() as u8);
        reply.extend_from_slice(value.as_bytes());
    }
    Some(reply)
}

/// DNS over UDP (ruix-acme's checks) and TCP (Pebble's).
async fn dns(socket: UdpSocket, tcp: TcpListener, records: Records) {
    let tcp_records = records.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let Ok((mut stream, _)) = tcp.accept().await else {
                return;
            };
            let records = tcp_records.clone();
            tokio::spawn(async move {
                loop {
                    let mut length = [0u8; 2];
                    if stream.read_exact(&mut length).await.is_err() {
                        return;
                    }
                    let mut query = vec![0u8; u16::from_be_bytes(length) as usize];
                    if stream.read_exact(&mut query).await.is_err() {
                        return;
                    }
                    let Some(reply) = answer(&query, &records) else {
                        return;
                    };
                    let mut framed = (reply.len() as u16).to_be_bytes().to_vec();
                    framed.extend_from_slice(&reply);
                    if stream.write_all(&framed).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    let mut buf = [0u8; 512];
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buf).await else {
            return;
        };
        if let Some(reply) = answer(&buf[..n], &records) {
            let _ = socket.send_to(&reply, from).await;
        }
    }
}

fn free_port() -> u16 {
    StdListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Pebble(std::process::Child);

impl Drop for Pebble {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_pebble(out: &Path, dir: &Path, dns: SocketAddr) -> (Pebble, u16, u16) {
    let (acme, management) = (free_port(), free_port());
    let certs = out.join("share/pebble/certs/localhost");
    let config = json!({"pebble": {
        "listenAddress": format!("127.0.0.1:{acme}"),
        "managementListenAddress": format!("127.0.0.1:{management}"),
        "certificate": certs.join("cert.pem"),
        "privateKey": certs.join("key.pem"),
        "httpPort": free_port(),
        "tlsPort": free_port(),
        "ocspResponderURL": "",
        "externalAccountBindingRequired": false,
        "retryAfter": {"authz": 1, "order": 1},
        "keyAlgorithm": "ecdsa",
    }});
    let path = dir.join("pebble.json");
    std::fs::write(&path, config.to_string()).unwrap();
    let child = std::process::Command::new(out.join("bin/pebble"))
        .arg("-config")
        .arg(&path)
        .arg("-dnsserver")
        .arg(dns.to_string())
        .env("PEBBLE_VA_NOSLEEP", "1")
        .env("PEBBLE_WFE_NONCEREJECT", "0")
        .env("PEBBLE_AUTHZREUSE", "0")
        .stdout(std::fs::File::create(dir.join("pebble.log")).unwrap())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while std::net::TcpStream::connect(("127.0.0.1", acme)).is_err() {
        assert!(Instant::now() < until, "Pebble did not start");
        std::thread::sleep(Duration::from_millis(100));
    }
    (Pebble(child), acme, management)
}

#[test]
fn certificates_come_from_an_acme_ca_through_dns_challenges() {
    let Some(out) = std::env::var_os("RUIX_PEBBLE").map(PathBuf::from) else {
        eprintln!("skipped: set RUIX_PEBBLE to the pebble-2.10.3 output");
        return;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let records: Records = Arc::default();
        let dns_socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dns_addr = dns_socket.local_addr().unwrap();
        let dns_tcp = TcpListener::bind(dns_addr).await.unwrap();
        tokio::spawn(dns(dns_socket, dns_tcp, records.clone()));
        let api = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api.local_addr().unwrap();
        let (api_records, next) = (records.clone(), Arc::new(Mutex::new(0)));
        tokio::spawn(async move {
            loop {
                let (stream, _) = api.accept().await.unwrap();
                let (records, next) = (api_records.clone(), next.clone());
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |r| cloudflare(r, records.clone(), next.clone())),
                ));
            }
        });
        let (_pebble, acme, management) = start_pebble(&out, dir.path(), dns_addr);
        let minica = out.join("share/pebble/certs/pebble.minica.pem");

        let token = dir.path().join("token");
        std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
        let certificates = dir.path().join("certificates");
        let args: Vec<String> = [
            "--directory",
            &format!("https://localhost:{acme}/dir"),
            "--accept-terms",
            "--account",
            &dir.path().join("account").display().to_string(),
            "--certificates",
            &certificates.display().to_string(),
            "--cloudflare-token-file",
            &token.display().to_string(),
            "--cloudflare-api",
            &format!("http://{api_addr}/client/v4"),
            "--ca-certificate",
            &minica.display().to_string(),
            "--resolver",
            &dns_addr.to_string(),
            "--certificate",
            "web=app.test,*.app.test",
            "--once",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let config = ruix_acme::Config::from_args(&args).unwrap();
        ruix_acme::run(config.clone()).await.unwrap();
        let web = certificates.join("web");
        assert_eq!(
            std::fs::read_to_string(web.join("domains")).unwrap(),
            "app.test\n*.app.test\n"
        );
        assert!(ruix_acme::renewal_reason(&web, &config.wanted["web"], 30).is_none());
        // The challenge records were removed.
        assert!(records.lock().unwrap().is_empty());
        // The second run reuses the account and has nothing to renew.
        let before = std::fs::read(web.join("fullchain.pem")).unwrap();
        ruix_acme::run(config.clone()).await.unwrap();
        assert_eq!(std::fs::read(web.join("fullchain.pem")).unwrap(), before);
        assert_eq!(
            std::fs::read_dir(dir.path().join("account"))
                .unwrap()
                .count(),
            1
        );

        // Served by the proxy, verified against Pebble's root.
        let http = ruix_acme::http_client(Some(&minica)).unwrap();
        let root = http
            .get(format!("https://localhost:{management}/roots/0"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let backend = dir.path().join("backend.sock");
        let backend_listener = tokio::net::UnixListener::bind(&backend).unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = backend_listener.accept().await.unwrap();
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(
                    TokioIo::new(stream),
                    service_fn(|_r: Request<Incoming>| async {
                        Ok::<_, Infallible>(Response::new(Full::new(Bytes::from("hello"))))
                    }),
                ));
            }
        });
        let proxy_config = ruix_proxy::Config::from_args(
            &[
                "--listen",
                "127.0.0.1:1",
                "--certificates",
                &certificates.display().to_string(),
                "--route",
                &format!("*.app.test=unix:{}", backend.display()),
            ]
            .map(String::from),
        )
        .unwrap();
        let provider = Arc::new(ruix_proxy::provider(false));
        let certs = Arc::new(ruix_proxy::Certificates::new(
            certificates.clone(),
            provider.clone(),
        ));
        assert_eq!(certs.reload(), Some(1));
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(
            ruix_proxy::tls_config(certs, provider).unwrap(),
        ));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        tokio::spawn(ruix_proxy::serve_tls(
            listener,
            acceptor,
            Arc::new(proxy_config),
        ));

        let root_path = dir.path().join("pebble-root.pem");
        std::fs::write(&root_path, root).unwrap();
        let client = reqwest::Client::builder()
            .use_preconfigured_tls({
                let mut roots = rustls::RootCertStore::empty();
                use rustls::pki_types::{CertificateDer, pem::PemObject};
                for cert in CertificateDer::pem_file_iter(&root_path).unwrap() {
                    roots.add(cert.unwrap()).unwrap();
                }
                let mut provider = rustls::crypto::aws_lc_rs::default_provider();
                provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
                rustls::ClientConfig::builder_with_provider(Arc::new(provider))
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_root_certificates(roots)
                    .with_no_client_auth()
            })
            .resolve("www.app.test", proxy_addr)
            .build()
            .unwrap();
        let response = client
            .get(format!("https://www.app.test:{}/", proxy_addr.port()))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.text().await.unwrap(), "hello");
    });
}

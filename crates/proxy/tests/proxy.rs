//! The proxy end to end, in one process: a test CA's certificates, a
//! backend on a Unix socket, and TLS clients with post-quantum and
//! classical key exchange.

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use ruix_proxy::{Backend, Certificates, Config, provider, serve_tls, tls_config};
use rustls::pki_types::{CertificateDer, ServerName};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio_rustls::{TlsAcceptor, TlsConnector};

struct Ca {
    issuer: Issuer<'static, KeyPair>,
    der: CertificateDer<'static>,
}

fn ca() -> Ca {
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    Ca {
        der: cert.der().clone(),
        issuer: Issuer::new(params, key),
    }
}

/// Write a certificate for `names` as the ACME client would.
fn issue(ca: &Ca, dir: &Path, names: &[&str]) {
    let params =
        CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = params.signed_by(&key, &ca.issuer).unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("fullchain.pem"), cert.pem()).unwrap();
    std::fs::write(dir.join("privkey.pem"), key.serialize_pem()).unwrap();
}

/// The backend: echoes what it was told about the request, and turns an
/// `Upgrade: echo` request into an echo connection.
async fn backend(mut request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("-")
            .to_owned()
    };
    if header("upgrade") == "echo" {
        let upgrade = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            let mut io = TokioIo::new(upgrade.await.unwrap());
            let mut buf = [0u8; 64];
            let n = io.read(&mut buf).await.unwrap();
            io.write_all(&buf[..n]).await.unwrap();
        });
        let mut response = Response::new(Full::new(Bytes::new()));
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        response
            .headers_mut()
            .insert("connection", "upgrade".parse().unwrap());
        response
            .headers_mut()
            .insert("upgrade", "echo".parse().unwrap());
        return Ok(response);
    }
    let body = format!(
        "host={} for={} proto={} fhost={} path={}",
        header("host"),
        header("x-forwarded-for"),
        header("x-forwarded-proto"),
        header("x-forwarded-host"),
        request.uri()
    );
    Ok(Response::new(Full::new(Bytes::from(body))))
}

fn client(ca: &Ca, classical_only: bool) -> TlsConnector {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca.der.clone()).unwrap();
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    if classical_only {
        provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519];
    } else {
        provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    }
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsConnector::from(Arc::new(config))
}

type Tls = tokio_rustls::client::TlsStream<TcpStream>;

async fn connect(connector: &TlsConnector, addr: SocketAddr, name: &str) -> std::io::Result<Tls> {
    let tcp = TcpStream::connect(addr).await?;
    connector
        .connect(ServerName::try_from(name.to_owned()).unwrap(), tcp)
        .await
}

async fn get(tls: Tls, host: &str, extra: &[(&str, &str)]) -> Response<Incoming> {
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let mut request = Request::builder()
        .uri("/page?q=1")
        .header("host", host)
        .header("x-forwarded-for", "6.6.6.6");
    for (name, value) in extra {
        request = request.header(*name, *value);
    }
    sender
        .send_request(request.body(Empty::<Bytes>::new()).unwrap())
        .await
        .unwrap()
}

async fn body(response: Response<Incoming>) -> String {
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

#[test]
fn the_proxy_serves_routed_hosts_over_post_quantum_tls() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let ca = ca();
        let certs = dir.path().join("certificates");
        issue(&ca, &certs.join("app"), &["app.test"]);

        let socket = dir.path().join("app.sock");
        let backend_listener = UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = backend_listener.accept().await.unwrap();
                tokio::spawn(
                    hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service_fn(backend))
                        .with_upgrades(),
                );
            }
        });

        let config = Config {
            listen: Vec::new(),
            redirect: Vec::new(),
            routes: BTreeMap::from([
                ("app.test".to_owned(), Backend::Unix(socket.clone())),
                ("new.test".to_owned(), Backend::Unix(socket.clone())),
            ]),
            certificates: certs.clone(),
            classical_key_exchange: false,
            hsts: true,
        };
        let provider = Arc::new(provider(false));
        let certificates = Arc::new(Certificates::new(certs.clone(), provider.clone()));
        assert_eq!(certificates.reload(), Some(1));
        assert_eq!(certificates.reload(), None);
        let acceptor = TlsAcceptor::from(Arc::new(
            tls_config(certificates.clone(), provider).unwrap(),
        ));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve_tls(listener, acceptor, Arc::new(config)));

        // A post-quantum client: the hybrid group is negotiated, and the
        // backend sees the proxy's forwarding headers, not the client's.
        let pq = client(&ca, false);
        let tls = connect(&pq, addr, "app.test").await.unwrap();
        let group = tls.get_ref().1.negotiated_key_exchange_group().unwrap();
        assert_eq!(format!("{:?}", group.name()), "X25519MLKEM768");
        let response = get(tls, "app.test", &[]).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()["strict-transport-security"],
            "max-age=31536000"
        );
        assert_eq!(
            body(response).await,
            "host=app.test for=127.0.0.1 proto=https fhost=app.test path=/page?q=1"
        );

        // A classical-only client is refused.
        let classical = client(&ca, true);
        assert!(connect(&classical, addr, "app.test").await.is_err());

        // Host must match the server name.
        let tls = connect(&pq, addr, "app.test").await.unwrap();
        let response = get(tls, "other.test", &[]).await;
        assert_eq!(response.status(), StatusCode::MISDIRECTED_REQUEST);

        // Upgrades pass through.
        let tls = connect(&pq, addr, "app.test").await.unwrap();
        let mut response = get(
            tls,
            "app.test",
            &[("connection", "upgrade"), ("upgrade", "echo")],
        )
        .await;
        assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
        let mut io = TokioIo::new(hyper::upgrade::on(&mut response).await.unwrap());
        io.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        io.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");

        // No certificate for new.test yet; once the ACME client writes one,
        // a reload serves it.
        assert!(connect(&pq, addr, "new.test").await.is_err());
        issue(&ca, &certs.join("new"), &["new.test"]);
        assert_eq!(certificates.reload(), Some(2));
        let tls = connect(&pq, addr, "new.test").await.unwrap();
        assert_eq!(get(tls, "new.test", &[]).await.status(), StatusCode::OK);

        // An unreachable backend is a 502.
        std::fs::remove_file(&socket).unwrap();
        let tls = connect(&pq, addr, "app.test").await.unwrap();
        assert_eq!(
            get(tls, "app.test", &[]).await.status(),
            StatusCode::BAD_GATEWAY
        );
    });
}

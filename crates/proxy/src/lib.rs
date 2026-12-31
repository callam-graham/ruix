//! ruix's reverse proxy (Phase 22): it terminates TLS for the machine's
//! web services and forwards each request, by host name, to a backend on
//! a Unix socket (so a backend container needs no network) or a TCP
//! address.
//!
//! - TLS 1.3 only. Key exchange is post-quantum: X25519MLKEM768 (or
//!   SECP256R1MLKEM768), hybrids of ML-KEM with a classical group, so a
//!   recorded session stays secret if either holds. Classical-only clients
//!   are refused unless `--classical-key-exchange`. Certificates are still
//!   classical (no public CA issues ML-DSA certificates yet).
//! - Certificates come from a directory the ACME client writes
//!   (`<dir>/<name>/fullchain.pem` and `privkey.pem`); each connection gets
//!   the first whose names cover its server name, and the directory is
//!   reread when it changes. The proxy holds no DNS credentials.
//! - HTTP/1.1, with WebSocket (and other) upgrades passed through. The
//!   request's `Host` must match the TLS server name (421 otherwise);
//!   `X-Forwarded-For`, `-Proto` and `-Host` are set by the proxy, never
//!   taken from the client.

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio_rustls::TlsAcceptor;

pub const USAGE: &str = "usage: ruix-proxy --listen ADDR [--listen ADDR ...] --certificates DIR
                  --route HOST=unix:/PATH|http://HOST:PORT [--route ...]
                  [--redirect-http ADDR] [--classical-key-exchange] [--no-hsts]";

/// Where a host's requests go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Backend {
    Unix(PathBuf),
    /// `host:port`, spoken to in plain HTTP (a service on this machine).
    Tcp(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub listen: Vec<SocketAddr>,
    /// Plain-HTTP listeners redirecting to HTTPS.
    pub redirect: Vec<SocketAddr>,
    /// Host (or `*.domain`) to backend.
    pub routes: BTreeMap<String, Backend>,
    pub certificates: PathBuf,
    pub classical_key_exchange: bool,
    /// Add `Strict-Transport-Security` when the backend sets none.
    pub hsts: bool,
}

fn host_name(s: &str) -> bool {
    let s = s.strip_prefix("*.").unwrap_or(s);
    !s.is_empty()
        && s.len() <= 253
        && s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl Config {
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let mut config = Config {
            listen: Vec::new(),
            redirect: Vec::new(),
            routes: BTreeMap::new(),
            certificates: PathBuf::new(),
            classical_key_exchange: false,
            hsts: true,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))
            };
            match arg.as_str() {
                "--listen" | "--redirect-http" => {
                    let text = value()?;
                    let addr: SocketAddr = text
                        .parse()
                        .map_err(|_| format!("{arg}: invalid address {text}"))?;
                    if arg == "--listen" {
                        config.listen.push(addr);
                    } else {
                        config.redirect.push(addr);
                    }
                }
                "--certificates" => config.certificates = PathBuf::from(value()?),
                "--route" => {
                    let text = value()?;
                    let (host, target) = text
                        .split_once('=')
                        .ok_or_else(|| format!("--route {text}: expected HOST=BACKEND"))?;
                    if !host_name(host) {
                        return Err(format!("--route {text}: invalid host name {host}"));
                    }
                    let backend = if let Some(path) = target.strip_prefix("unix:") {
                        if !path.starts_with('/') {
                            return Err(format!("--route {text}: socket path must be absolute"));
                        }
                        Backend::Unix(PathBuf::from(path))
                    } else if let Some(addr) = target.strip_prefix("http://") {
                        let addr = addr.trim_end_matches('/');
                        if addr.is_empty() || addr.contains('/') || !addr.contains(':') {
                            return Err(format!("--route {text}: expected http://HOST:PORT"));
                        }
                        Backend::Tcp(addr.to_owned())
                    } else {
                        return Err(format!(
                            "--route {text}: backend is unix:/PATH or http://HOST:PORT"
                        ));
                    };
                    if config.routes.insert(host.to_owned(), backend).is_some() {
                        return Err(format!("--route: {host} routed twice"));
                    }
                }
                "--classical-key-exchange" => config.classical_key_exchange = true,
                "--no-hsts" => config.hsts = false,
                _ => return Err(format!("unknown argument {arg}\n{USAGE}")),
            }
        }
        if config.listen.is_empty()
            || config.routes.is_empty()
            || config.certificates.as_os_str().is_empty()
        {
            return Err(USAGE.into());
        }
        Ok(config)
    }

    /// The backend for `host`: an exact route, else a wildcard one.
    pub fn backend(&self, host: &str) -> Option<&Backend> {
        self.routes.get(host).or_else(|| {
            let (_, parent) = host.split_once('.')?;
            self.routes.get(&format!("*.{parent}"))
        })
    }
}

/// The certificates of the directory the ACME client writes.
pub struct Certificates {
    dir: PathBuf,
    provider: Arc<CryptoProvider>,
    keys: RwLock<Vec<Arc<CertifiedKey>>>,
    /// The files and modification times last loaded.
    loaded: Mutex<Vec<(PathBuf, Option<SystemTime>, u64)>>,
}

impl std::fmt::Debug for Certificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Certificates")
            .field("dir", &self.dir)
            .finish()
    }
}

impl Certificates {
    pub fn new(dir: PathBuf, provider: Arc<CryptoProvider>) -> Self {
        Self {
            dir,
            provider,
            keys: RwLock::new(Vec::new()),
            loaded: Mutex::new(Vec::new()),
        }
    }

    /// The certificate directories (with both files), sorted.
    fn files(&self) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
        let mut found = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return found;
        };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            for file in ["fullchain.pem", "privkey.pem"] {
                let path = dir.join(file);
                if let Ok(m) = std::fs::metadata(&path) {
                    found.push((path, m.modified().ok(), m.len()));
                }
            }
        }
        found
    }

    fn load_one(&self, dir: &Path) -> Result<CertifiedKey, String> {
        let chain = CertificateDer::pem_file_iter(dir.join("fullchain.pem"))
            .and_then(|i| i.collect::<Result<Vec<_>, _>>())
            .map_err(|e| format!("fullchain.pem: {e}"))?;
        if chain.is_empty() {
            return Err("fullchain.pem holds no certificate".into());
        }
        let key = PrivateKeyDer::from_pem_file(dir.join("privkey.pem"))
            .map_err(|e| format!("privkey.pem: {e}"))?;
        let key = self
            .provider
            .key_provider
            .load_private_key(key)
            .map_err(|e| format!("privkey.pem: {e}"))?;
        let certified = CertifiedKey::new(chain, key);
        certified
            .keys_match()
            .map_err(|e| format!("key does not match certificate: {e}"))?;
        Ok(certified)
    }

    /// Reload every certificate if the directory changed. Returns how many
    /// are loaded, or `None` if nothing changed. A broken certificate is
    /// reported and skipped (the others stay served).
    pub fn reload(&self) -> Option<usize> {
        let files = self.files();
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if *loaded == files && !files.is_empty() {
            return None;
        }
        let mut dirs: Vec<&Path> = files.iter().filter_map(|(p, _, _)| p.parent()).collect();
        dirs.dedup();
        let mut keys = Vec::new();
        for dir in dirs {
            match self.load_one(dir) {
                Ok(key) => keys.push(Arc::new(key)),
                Err(e) => eprintln!("ruix-proxy: certificate {}: {e}", dir.display()),
            }
        }
        let count = keys.len();
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = keys;
        *loaded = files;
        Some(count)
    }

    fn find(&self, name: &str) -> Option<Arc<CertifiedKey>> {
        let name = ServerName::try_from(name).ok()?;
        let keys = self.keys.read().unwrap_or_else(|e| e.into_inner());
        keys.iter()
            .find(|k| {
                webpki::EndEntityCert::try_from(&k.cert[0])
                    .is_ok_and(|c| c.verify_is_valid_for_subject_name(&name).is_ok())
            })
            .cloned()
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.find(hello.server_name()?)
    }
}

/// The key exchange groups: the post-quantum hybrids, and the classical
/// groups after them only if `classical`.
pub fn provider(classical: bool) -> CryptoProvider {
    use rustls::crypto::aws_lc_rs::{default_provider, kx_group};
    let mut provider = default_provider();
    let hybrids = [kx_group::X25519MLKEM768, kx_group::SECP256R1MLKEM768];
    let mut groups = hybrids.to_vec();
    if classical {
        groups.extend(
            provider
                .kx_groups
                .iter()
                .filter(|g| !hybrids.iter().any(|h| h.name() == g.name())),
        );
    }
    provider.kx_groups = groups;
    provider
}

pub fn tls_config(
    certificates: Arc<Certificates>,
    provider: Arc<CryptoProvider>,
) -> Result<rustls::ServerConfig, String> {
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_cert_resolver(certificates);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

type Body = BoxBody<Bytes, hyper::Error>;

fn text(status: StatusCode, message: &str) -> Response<Body> {
    let mut response = Response::new(
        Full::new(Bytes::from(format!("{message}\n")))
            .map_err(|never| match never {})
            .boxed(),
    );
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

/// The request's host, lowercase and without a port.
fn request_host<B>(request: &Request<B>) -> Option<String> {
    let raw = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| request.uri().authority().map(|a| a.as_str()))?;
    let host = match raw.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => raw,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host_name(&host).then_some(host)
}

/// Remove the hop-by-hop headers (RFC 9110 section 7.6.1), including those
/// the `Connection` header names.
fn strip_hop_by_hop(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        header::CONNECTION,
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ] {
        headers.remove(name);
    }
    for name in ["keep-alive", "proxy-connection"] {
        headers.remove(name);
    }
}

/// The protocol a request asks to upgrade to.
fn upgrade_of(headers: &HeaderMap) -> Option<HeaderValue> {
    let wants = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|t| t.trim().eq_ignore_ascii_case("upgrade"));
    wants
        .then(|| headers.get(header::UPGRADE).cloned())
        .flatten()
}

async fn send<T>(io: T, request: Request<Incoming>) -> Result<Response<Incoming>, String>
where
    T: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())
}

async fn forward(
    backend: &Backend,
    request: Request<Incoming>,
) -> Result<Response<Incoming>, String> {
    let connect = Duration::from_secs(10);
    match backend {
        Backend::Unix(path) => {
            let stream = tokio::time::timeout(connect, UnixStream::connect(path))
                .await
                .map_err(|_| "connection timed out".to_owned())?
                .map_err(|e| format!("{}: {e}", path.display()))?;
            send(TokioIo::new(stream), request).await
        }
        Backend::Tcp(addr) => {
            let stream = tokio::time::timeout(connect, TcpStream::connect(addr.as_str()))
                .await
                .map_err(|_| "connection timed out".to_owned())?
                .map_err(|e| format!("{addr}: {e}"))?;
            send(TokioIo::new(stream), request).await
        }
    }
}

/// Handle one request from `peer`, whose TLS server name was `sni`.
pub async fn handle(
    mut request: Request<Incoming>,
    peer: SocketAddr,
    sni: Option<String>,
    config: Arc<Config>,
) -> Result<Response<Body>, Infallible> {
    let Some(host) = request_host(&request) else {
        return Ok(text(StatusCode::BAD_REQUEST, "missing or invalid Host"));
    };
    if sni.as_deref() != Some(host.as_str()) {
        return Ok(text(
            StatusCode::MISDIRECTED_REQUEST,
            "Host does not match the TLS server name",
        ));
    }
    let Some(backend) = config.backend(&host).cloned() else {
        return Ok(text(StatusCode::NOT_FOUND, "no such site"));
    };
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let upgrade = upgrade_of(request.headers());
    let client_upgrade = upgrade.as_ref().map(|_| hyper::upgrade::on(&mut request));
    let (mut parts, body) = request.into_parts();
    strip_hop_by_hop(&mut parts.headers);
    if let Some(protocol) = &upgrade {
        parts
            .headers
            .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        parts.headers.insert(header::UPGRADE, protocol.clone());
    }
    for name in [
        "x-forwarded-for",
        "x-forwarded-proto",
        "x-forwarded-host",
        "forwarded",
    ] {
        parts.headers.remove(name);
    }
    let forwarded = [
        ("x-forwarded-for", peer.ip().to_string()),
        ("x-forwarded-proto", "https".to_owned()),
        ("x-forwarded-host", host.clone()),
    ];
    for (name, value) in forwarded {
        if let Ok(value) = HeaderValue::from_str(&value) {
            parts.headers.insert(name, value);
        }
    }
    if let Ok(value) = HeaderValue::from_str(&host) {
        parts.headers.insert(header::HOST, value);
    }
    let origin_form = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_owned();
    parts.uri = match origin_form.parse() {
        Ok(uri) => uri,
        Err(_) => return Ok(text(StatusCode::BAD_REQUEST, "invalid request target")),
    };
    parts.version = hyper::Version::HTTP_11;
    let mut response = match forward(&backend, Request::from_parts(parts, body)).await {
        Ok(response) => response,
        Err(e) => {
            eprintln!("ruix-proxy: {host}: backend: {e}");
            return Ok(text(StatusCode::BAD_GATEWAY, "the service is unavailable"));
        }
    };
    eprintln!(
        "ruix-proxy: {peer} {host} {method} {path} {}",
        response.status().as_u16()
    );
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let Some(client_upgrade) = client_upgrade else {
            return Ok(text(StatusCode::BAD_GATEWAY, "unexpected protocol switch"));
        };
        let backend_upgrade = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let (Ok(client), Ok(backend)) = (client_upgrade.await, backend_upgrade.await) {
                let _ = tokio::io::copy_bidirectional(
                    &mut TokioIo::new(client),
                    &mut TokioIo::new(backend),
                )
                .await;
            }
        });
        let (parts, _) = response.into_parts();
        return Ok(Response::from_parts(
            parts,
            Empty::new().map_err(|never| match never {}).boxed(),
        ));
    }
    let (mut parts, body) = response.into_parts();
    strip_hop_by_hop(&mut parts.headers);
    if config.hsts
        && !parts
            .headers
            .contains_key(header::STRICT_TRANSPORT_SECURITY)
    {
        parts.headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    Ok(Response::from_parts(parts, body.boxed()))
}

/// Redirect a plain-HTTP request for a routed host to HTTPS.
fn redirect(request: Request<Incoming>, config: &Config) -> Response<Body> {
    let Some(host) = request_host(&request).filter(|h| config.backend(h).is_some()) else {
        return text(StatusCode::NOT_FOUND, "no such site");
    };
    let target = request
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/");
    let mut response = text(StatusCode::PERMANENT_REDIRECT, "use HTTPS");
    if let Ok(location) = HeaderValue::from_str(&format!("https://{host}{target}")) {
        response.headers_mut().insert(header::LOCATION, location);
    }
    response
}

/// How many connections are served at once.
const MAX_CONNECTIONS: usize = 4096;

/// Serve the TLS listener `listener` until the process ends.
pub async fn serve_tls(listener: TcpListener, acceptor: TlsAcceptor, config: Arc<Config>) {
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                eprintln!("ruix-proxy: accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let (acceptor, config) = (acceptor.clone(), config.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let tls =
                match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp)).await {
                    Ok(Ok(tls)) => tls,
                    _ => return,
                };
            let sni = tls
                .get_ref()
                .1
                .server_name()
                .map(|s| s.to_ascii_lowercase());
            let service =
                service_fn(move |request| handle(request, peer, sni.clone(), config.clone()));
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(30))
                .serve_connection(TokioIo::new(tls), service)
                .with_upgrades()
                .await;
        });
    }
}

/// Serve a plain-HTTP listener that only redirects to HTTPS.
pub async fn serve_redirect(listener: TcpListener, config: Arc<Config>) {
    // Independent per-listener budget. Redirects cannot consume TLS permits.
    redirect_loop(
        listener,
        config,
        Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS)),
    )
    .await;
}

async fn redirect_loop(
    listener: TcpListener,
    config: Arc<Config>,
    slots: Arc<tokio::sync::Semaphore>,
) {
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let config = config.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let service = service_fn(move |request| {
                let response = redirect(request, &config);
                async move { Ok::<_, Infallible>(response) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(30))
                .serve_connection(TokioIo::new(tcp), service)
                .await;
        });
    }
}

/// Run the proxy: bind every listener, load the certificates, and serve,
/// rereading the certificate directory every `reload` interval.
pub async fn run(config: Config, reload: Duration) -> Result<(), String> {
    let provider = Arc::new(provider(config.classical_key_exchange));
    let certificates = Arc::new(Certificates::new(
        config.certificates.clone(),
        provider.clone(),
    ));
    match certificates.reload() {
        Some(0) | None => eprintln!(
            "ruix-proxy: no certificates in {} yet; waiting for them",
            config.certificates.display()
        ),
        Some(n) => eprintln!("ruix-proxy: {n} certificate(s) loaded"),
    }
    let acceptor = TlsAcceptor::from(Arc::new(tls_config(certificates.clone(), provider)?));
    let config = Arc::new(config);
    let mut tasks = Vec::new();
    for addr in &config.listen {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("listen on {addr}: {e}"))?;
        eprintln!("ruix-proxy: HTTPS on {addr}");
        tasks.push(tokio::spawn(serve_tls(
            listener,
            acceptor.clone(),
            config.clone(),
        )));
    }
    for addr in &config.redirect {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("listen on {addr}: {e}"))?;
        eprintln!("ruix-proxy: HTTP redirects on {addr}");
        tasks.push(tokio::spawn(serve_redirect(listener, config.clone())));
    }
    tasks.push(tokio::spawn(async move {
        loop {
            tokio::time::sleep(reload).await;
            if let Some(n) = certificates.reload() {
                eprintln!("ruix-proxy: certificates changed; {n} loaded");
            }
        }
    }));
    for task in tasks {
        let _ = task.await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn redirect_saturation_and_recovery() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let config = Config::from_args(&args("--listen 127.0.0.1:443 --certificates /tmp --route app.example.org=http://127.0.0.1:8080")).unwrap();
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let slots = Arc::new(tokio::sync::Semaphore::new(1));
                let server = tokio::spawn(redirect_loop(listener, Arc::new(config), slots.clone()));
                let held = TcpStream::connect(addr).await.unwrap();
                while slots.available_permits() != 0 { tokio::task::yield_now().await; }
                let mut excess = TcpStream::connect(addr).await.unwrap();
                assert_eq!(excess.read(&mut [0]).await.unwrap(), 0);
                drop(held);
                drop(slots.acquire().await.unwrap());
                let mut next = TcpStream::connect(addr).await.unwrap();
                next.write_all(b"GET / HTTP/1.1\r\nHost: app.example.org\r\nConnection: close\r\n\r\n").await.unwrap();
                let mut reply = String::new();
                next.read_to_string(&mut reply).await.unwrap();
                assert!(reply.starts_with("HTTP/1.1 308"));
                drop(slots.acquire().await.unwrap());
                server.abort();
            }).await.unwrap();
        });
    }

    #[test]
    fn arguments_parse_and_mistakes_are_refused() {
        let config = Config::from_args(&args(
            "--listen 0.0.0.0:443 --redirect-http 0.0.0.0:80 --certificates /var/lib/acme \
             --route app.example.org=unix:/run/app/http.sock --route *.lab.example.org=http://127.0.0.1:8080",
        ))
        .unwrap();
        assert_eq!(config.listen.len(), 1);
        assert!(!config.classical_key_exchange);
        assert_eq!(
            config.backend("app.example.org"),
            Some(&Backend::Unix("/run/app/http.sock".into()))
        );
        assert_eq!(
            config.backend("git.lab.example.org"),
            Some(&Backend::Tcp("127.0.0.1:8080".into()))
        );
        assert_eq!(config.backend("example.org"), None);
        for bad in [
            "--listen 0.0.0.0:443 --certificates /c",
            "--listen nowhere --certificates /c --route a.org=unix:/s",
            "--listen 0.0.0.0:443 --certificates /c --route A.org=unix:/s",
            "--listen 0.0.0.0:443 --certificates /c --route a.org=unix:relative",
            "--listen 0.0.0.0:443 --certificates /c --route a.org=https://x:1",
            "--listen 0.0.0.0:443 --certificates /c --route a.org=unix:/s --route a.org=unix:/t",
        ] {
            assert!(Config::from_args(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn hop_by_hop_headers_are_removed() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONNECTION,
            HeaderValue::from_static("keep-alive, x-secret"),
        );
        headers.insert("x-secret", HeaderValue::from_static("1"));
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        strip_hop_by_hop(&mut headers);
        assert_eq!(headers.len(), 1);
        assert!(headers.contains_key(header::ACCEPT));
    }

    #[test]
    fn only_hybrid_groups_unless_classical() {
        let names = |p: CryptoProvider| -> Vec<String> {
            p.kx_groups
                .iter()
                .map(|g| format!("{:?}", g.name()))
                .collect()
        };
        assert_eq!(
            names(provider(false)),
            ["X25519MLKEM768", "secp256r1MLKEM768"]
        );
        let classical = names(provider(true));
        assert_eq!(classical[0], "X25519MLKEM768");
        assert!(classical.contains(&"X25519".to_owned()));
    }
}

//! ruix's ACME client (Phase 22): it keeps certificates for the reverse
//! proxy, proving control of each domain with DNS-01 challenges, the TXT
//! records written through Cloudflare's API. It runs as its own service,
//! so only it holds the DNS token; the proxy only reads the certificates.
//!
//! For each `--certificate NAME=DOMAIN,...` it writes
//! `<certificates>/<NAME>/fullchain.pem`, `privkey.pem` (mode 0640) and
//! `domains`, and renews a certificate when it is missing, its domains
//! changed, or it expires within `--renew-days`. The account key is kept in
//! the `--account` directory. Account and certificate keys are ECDSA P-256:
//! no public CA issues post-quantum certificates yet (the proxy's key
//! exchange is post-quantum regardless). Connections to the CA and to
//! Cloudflare prefer post-quantum key exchange.

pub mod cloudflare;
pub mod der;
pub mod dns;

use bytes::Bytes;
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType,
    HttpClient, Identifier, NewAccount, NewOrder, OrderStatus, RetryPolicy,
};
use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const USAGE: &str =
    "usage: ruix-acme --directory URL --accept-terms --account DIR --certificates DIR
                 --cloudflare-token-file FILE --certificate NAME=DOMAIN[,DOMAIN...] ...
                 [--email ADDRESS] [--ca-certificate FILE] [--cloudflare-api URL]
                 [--resolver IP:PORT ...] [--renew-days N] [--interval-hours N] [--once]";

pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub directory: String,
    pub email: Option<String>,
    pub account: PathBuf,
    pub certificates: PathBuf,
    /// Name to domains.
    pub wanted: BTreeMap<String, Vec<String>>,
    pub token_file: PathBuf,
    pub cloudflare_api: String,
    /// An extra trusted root for the CA's and Cloudflare's servers (tests).
    pub ca_certificate: Option<PathBuf>,
    /// Resolvers asked whether a challenge record is visible yet.
    pub resolvers: Vec<SocketAddr>,
    pub renew_days: u64,
    pub interval: Duration,
    pub once: bool,
}

fn domain(s: &str) -> bool {
    let s = s.strip_prefix("*.").unwrap_or(s);
    s.contains('.')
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
            directory: String::new(),
            email: None,
            account: PathBuf::new(),
            certificates: PathBuf::new(),
            wanted: BTreeMap::new(),
            token_file: PathBuf::new(),
            cloudflare_api: cloudflare::API.into(),
            ca_certificate: None,
            resolvers: Vec::new(),
            renew_days: 30,
            interval: Duration::from_secs(12 * 3600),
            once: false,
        };
        let mut terms = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))
            };
            match arg.as_str() {
                "--directory" => config.directory = value()?,
                "--email" => config.email = Some(value()?),
                "--account" => config.account = value()?.into(),
                "--certificates" => config.certificates = value()?.into(),
                "--cloudflare-token-file" => config.token_file = value()?.into(),
                "--cloudflare-api" => config.cloudflare_api = value()?,
                "--ca-certificate" => config.ca_certificate = Some(value()?.into()),
                "--resolver" => {
                    let text = value()?;
                    config.resolvers.push(
                        text.parse()
                            .map_err(|_| format!("--resolver: invalid address {text}"))?,
                    );
                }
                "--renew-days" => {
                    config.renew_days = value()?
                        .parse()
                        .map_err(|_| "--renew-days: expected a number".to_owned())?
                }
                "--interval-hours" => {
                    let hours: u64 = value()?
                        .parse()
                        .map_err(|_| "--interval-hours: expected a number".to_owned())?;
                    config.interval = Duration::from_secs(hours.max(1) * 3600);
                }
                "--certificate" => {
                    let text = value()?;
                    let (name, domains) = text
                        .split_once('=')
                        .ok_or_else(|| format!("--certificate {text}: expected NAME=DOMAIN,..."))?;
                    let ok_name = !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                        && !name.starts_with('.');
                    let domains: Vec<String> = domains.split(',').map(str::to_owned).collect();
                    if !ok_name {
                        return Err(format!("--certificate {text}: invalid name {name}"));
                    }
                    if let Some(bad) = domains.iter().find(|d| !domain(d)) {
                        return Err(format!("--certificate {text}: invalid domain {bad}"));
                    }
                    if config.wanted.insert(name.to_owned(), domains).is_some() {
                        return Err(format!("--certificate: {name} given twice"));
                    }
                }
                "--accept-terms" => terms = true,
                "--once" => config.once = true,
                _ => return Err(format!("unknown argument {arg}\n{USAGE}")),
            }
        }
        if !terms {
            return Err(
                "--accept-terms is required: it agrees to the CA's terms of service".into(),
            );
        }
        if config.directory.is_empty()
            || config.account.as_os_str().is_empty()
            || config.certificates.as_os_str().is_empty()
            || config.token_file.as_os_str().is_empty()
            || config.wanted.is_empty()
        {
            return Err(USAGE.into());
        }
        if config.resolvers.is_empty() {
            config.resolvers.push(SocketAddr::from(([1, 1, 1, 1], 53)));
        }
        Ok(config)
    }
}

/// HTTPS for instant-acme and Cloudflare: rustls preferring post-quantum
/// key exchange, trusting Mozilla's roots (built in: a container has no
/// system certificate store) and `extra`.
pub fn http_client(extra: Option<&Path>) -> Result<reqwest::Client, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = extra {
        use rustls::pki_types::{CertificateDer, pem::PemObject};
        for cert in
            CertificateDer::pem_file_iter(path).map_err(|e| format!("{}: {e}", path.display()))?
        {
            let cert = cert.map_err(|e| format!("{}: {e}", path.display()))?;
            roots
                .add(cert)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .timeout(Duration::from_secs(60))
        .user_agent("ruix-acme")
        .build()
        .map_err(|e| e.to_string())
}

struct Http(reqwest::Client);

impl HttpClient for Http {
    fn request(
        &self,
        request: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let client = self.0.clone();
        Box::pin(async move {
            let other = |e: Box<dyn std::error::Error + Send + Sync>| instant_acme::Error::Other(e);
            let (parts, body) = request.into_parts();
            let body = http_body_util::BodyExt::collect(body)
                .await
                .map(|c| c.to_bytes())
                .unwrap_or_else(|never| match never {});
            let response = client
                .request(parts.method, parts.uri.to_string())
                .headers(parts.headers)
                .body(body)
                .send()
                .await
                .map_err(|e| other(Box::new(e)))?;
            let mut builder = http::Response::builder().status(response.status());
            for (name, value) in response.headers() {
                builder = builder.header(name, value);
            }
            let bytes = response.bytes().await.map_err(|e| other(Box::new(e)))?;
            let (parts, ()) = builder
                .body(())
                .map_err(|e| other(Box::new(e)))?
                .into_parts();
            Ok(BytesResponse {
                parts,
                body: Box::new(bytes),
            })
        })
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Why `name`'s certificate needs (re)issuing, if it does.
pub fn renewal_reason(dir: &Path, domains: &[String], renew_days: u64) -> Option<String> {
    let recorded = std::fs::read_to_string(dir.join("domains")).unwrap_or_default();
    if recorded.lines().collect::<Vec<_>>()
        != domains.iter().map(String::as_str).collect::<Vec<_>>()
    {
        return Some(if recorded.is_empty() {
            "no certificate yet".into()
        } else {
            "its domains changed".into()
        });
    }
    let chain = match std::fs::read_to_string(dir.join("fullchain.pem")) {
        Ok(chain) => chain,
        Err(_) => return Some("no certificate yet".into()),
    };
    match der::first_certificate_not_after(&chain) {
        Some(expiry) if expiry > now() + renew_days * 86400 => None,
        Some(expiry) => Some(format!(
            "it expires in {} days",
            expiry.saturating_sub(now()) / 86400
        )),
        None => Some("its certificate is unreadable".into()),
    }
}

/// Write a file through a temporary name, so readers see the old or the
/// new contents.
fn replace(path: &Path, contents: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    let temporary = path.with_extension("new");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(&temporary)?;
    file.write_all(contents)?;
    file.sync_all()?;
    std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(mode))?;
    std::fs::rename(&temporary, path)
}

pub struct Client {
    config: Config,
    http: reqwest::Client,
    cloudflare: cloudflare::Cloudflare,
    account: Account,
}

impl Client {
    /// Load (or create and save) the account, and read the DNS token.
    pub async fn new(config: Config) -> Result<Self, String> {
        let http = http_client(config.ca_certificate.as_deref())?;
        let token = std::fs::read_to_string(&config.token_file)
            .map_err(|e| format!("{}: {e}", config.token_file.display()))?
            .trim()
            .to_owned();
        let cloudflare = cloudflare::Cloudflare::new(http.clone(), &config.cloudflare_api, token);
        std::fs::create_dir_all(&config.account)
            .map_err(|e| format!("{}: {e}", config.account.display()))?;
        // One account per CA directory.
        let host: String = config
            .directory
            .split('/')
            .nth(2)
            .unwrap_or("ca")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let saved = config.account.join(format!("account-{host}.json"));
        let builder = || Account::builder_with_http(Box::new(Http(http.clone())));
        let account = match std::fs::read(&saved) {
            Ok(bytes) => {
                let credentials: AccountCredentials = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("{}: {e}", saved.display()))?;
                builder()
                    .from_credentials(credentials)
                    .await
                    .map_err(|e| format!("load account: {e}"))?
            }
            Err(_) => {
                let contact: Vec<String> =
                    config.email.iter().map(|e| format!("mailto:{e}")).collect();
                let contact: Vec<&str> = contact.iter().map(String::as_str).collect();
                let (account, credentials) = builder()
                    .create(
                        &NewAccount {
                            contact: &contact,
                            terms_of_service_agreed: true,
                            only_return_existing: false,
                        },
                        config.directory.clone(),
                        None,
                    )
                    .await
                    .map_err(|e| format!("create account: {e}"))?;
                let json = serde_json::to_vec(&credentials).map_err(|e| e.to_string())?;
                replace(&saved, &json, 0o600).map_err(|e| format!("{}: {e}", saved.display()))?;
                eprintln!("ruix-acme: created an account at {}", config.directory);
                account
            }
        };
        Ok(Self {
            config,
            http,
            cloudflare,
            account,
        })
    }

    /// Issue (or renew) the certificates that need it. Returns the names
    /// that failed, with why.
    pub async fn round(&self) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        for (name, domains) in &self.config.wanted {
            let dir = self.config.certificates.join(name);
            let Some(reason) = renewal_reason(&dir, domains, self.config.renew_days) else {
                continue;
            };
            eprintln!("ruix-acme: {name}: issuing, since {reason}");
            match self.issue(&dir, domains).await {
                Ok(()) => eprintln!("ruix-acme: {name}: certificate written"),
                Err(e) => {
                    eprintln!("ruix-acme: {name}: {e}");
                    failed.push((name.clone(), e));
                }
            }
        }
        failed
    }

    async fn issue(&self, dir: &Path, domains: &[String]) -> Result<(), String> {
        let identifiers: Vec<Identifier> =
            domains.iter().map(|d| Identifier::Dns(d.clone())).collect();
        let mut order = self
            .account
            .new_order(&NewOrder::new(&identifiers))
            .await
            .map_err(|e| format!("new order: {e}"))?;
        // Publish every challenge's record, then wait until each is seen.
        let mut records = Vec::new();
        let result = async {
            let mut authorizations = order.authorizations();
            while let Some(authorization) = authorizations.next().await {
                let mut authorization = authorization.map_err(|e| format!("authorization: {e}"))?;
                match authorization.status {
                    AuthorizationStatus::Pending => {}
                    AuthorizationStatus::Valid => continue,
                    status => return Err(format!("authorization is {status:?}")),
                }
                let challenge = authorization
                    .challenge(ChallengeType::Dns01)
                    .ok_or("the CA offers no DNS-01 challenge")?;
                let identifier = challenge.identifier().to_string();
                let record = format!(
                    "_acme-challenge.{}",
                    identifier.strip_prefix("*.").unwrap_or(&identifier)
                );
                let value = challenge.key_authorization().dns_value();
                let id = self.cloudflare.create_txt(&record, &value).await?;
                records.push((id, record, value));
            }
            for (_, record, value) in &records {
                dns::wait_for_txt(
                    &self.config.resolvers,
                    record,
                    value,
                    Duration::from_secs(300),
                )
                .await?;
            }
            let mut authorizations = order.authorizations();
            while let Some(authorization) = authorizations.next().await {
                let mut authorization = authorization.map_err(|e| format!("authorization: {e}"))?;
                if authorization.status != AuthorizationStatus::Pending {
                    continue;
                }
                let mut challenge = authorization
                    .challenge(ChallengeType::Dns01)
                    .ok_or("the CA offers no DNS-01 challenge")?;
                challenge
                    .set_ready()
                    .await
                    .map_err(|e| format!("challenge: {e}"))?;
            }
            let retries = RetryPolicy::new()
                .initial_delay(Duration::from_secs(2))
                .timeout(Duration::from_secs(300));
            let status = order
                .poll_ready(&retries)
                .await
                .map_err(|e| format!("order: {e}"))?;
            if status != OrderStatus::Ready {
                return Err(format!("the order is {status:?}, not ready"));
            }
            let key = order
                .finalize()
                .await
                .map_err(|e| format!("finalize: {e}"))?;
            let chain = order
                .poll_certificate(&retries)
                .await
                .map_err(|e| format!("certificate: {e}"))?;
            Ok((key, chain))
        }
        .await;
        for (id, record, _) in &records {
            if let Err(e) = self.cloudflare.delete(id).await {
                eprintln!("ruix-acme: remove {record}: {e}");
            }
        }
        let (key, chain) = result?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o750));
        let write = |file: &str, contents: &[u8], mode| {
            replace(&dir.join(file), contents, mode).map_err(|e| format!("{file}: {e}"))
        };
        write("privkey.pem", key.as_bytes(), 0o640)?;
        write("fullchain.pem", chain.as_bytes(), 0o640)?;
        write("domains", (domains.join("\n") + "\n").as_bytes(), 0o640)?;
        Ok(())
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }
}

/// Run until stopped (or one round with `--once`; it fails if a
/// certificate could not be issued). After a failure the next round is in
/// an hour.
pub async fn run(config: Config) -> Result<(), String> {
    let once = config.once;
    let interval = config.interval;
    let client = Client::new(config).await?;
    loop {
        let failed = client.round().await;
        if once {
            return if failed.is_empty() {
                Ok(())
            } else {
                Err(format!("{} certificate(s) not issued", failed.len()))
            };
        }
        let wait = if failed.is_empty() {
            interval
        } else {
            interval.min(Duration::from_secs(3600))
        };
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn arguments_parse_and_mistakes_are_refused() {
        let base = "--directory https://ca/dir --account /a --certificates /c \
                    --cloudflare-token-file /run/secrets/acme/token";
        let config = Config::from_args(&args(&format!(
            "{base} --accept-terms --certificate web=example.org,*.example.org"
        )))
        .unwrap();
        assert_eq!(config.wanted["web"], ["example.org", "*.example.org"]);
        assert_eq!(config.resolvers, [SocketAddr::from(([1, 1, 1, 1], 53))]);
        for bad in [
            format!("{base} --certificate web=example.org"),
            format!("{base} --accept-terms"),
            format!("{base} --accept-terms --certificate web=Example.org"),
            format!("{base} --accept-terms --certificate web=localhost"),
            format!("{base} --accept-terms --certificate ../x=example.org"),
        ] {
            assert!(Config::from_args(&args(&bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn certificates_are_renewed_when_missing_changed_or_expiring() {
        let dir = tempfile::tempdir().unwrap();
        let domains = vec!["example.org".to_owned()];
        assert_eq!(
            renewal_reason(dir.path(), &domains, 30).as_deref(),
            Some("no certificate yet")
        );
        std::fs::write(dir.path().join("domains"), "other.org\n").unwrap();
        assert_eq!(
            renewal_reason(dir.path(), &domains, 30).as_deref(),
            Some("its domains changed")
        );
        std::fs::write(dir.path().join("domains"), "example.org\n").unwrap();
        std::fs::write(dir.path().join("fullchain.pem"), der::tests::PEM).unwrap();
        // The test certificate expires in 2036.
        assert_eq!(renewal_reason(dir.path(), &domains, 30), None);
        assert!(renewal_reason(dir.path(), &domains, 365 * 20).is_some());
    }
}

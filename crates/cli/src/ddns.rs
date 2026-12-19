//! `ruix ddns` (Phase 25b): keep a DNS name at this machine's public
//! address, as `dynamic-dns-service-type` runs it on a router whose ISP
//! changes its address.
//!
//! The address comes from an interface (`--interface`) when it holds a
//! public one (a router given the public address, by an ISP router's
//! "advanced DMZ" for instance), else from an HTTPS address echo
//! (`--ip-url`, by default the provider's), which sees the address the
//! ISP router translates to. IPv6 is optional (`--ipv6-interface`, a
//! global address). The record is updated at start and whenever the
//! address changes, checked every `--interval` seconds (once without).
//!
//! Providers: `desec` (deSEC's update API), `cloudflare` (its v4 API; the
//! record must exist, `--zone-id` names its zone) and `dyndns2` (the
//! protocol most providers speak, at `--server`). The token is read from
//! `--token-file` (a `/run/secrets` secret). Plain HTTP is refused unless
//! `--allow-http` (the gate's stand-in server): the token would travel in
//! clear.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provider {
    Desec,
    Cloudflare { zone: String },
    Dyndns2 { server: String, username: String },
}

#[derive(Clone, Debug)]
pub struct Config {
    pub provider: Provider,
    pub hostname: String,
    pub token: String,
    pub interface: Option<String>,
    pub allow_private: bool,
    pub ip_url: Option<String>,
    pub ipv6_interface: Option<String>,
}

/// The addresses to publish.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    pub v4: Option<Ipv4Addr>,
    pub v6: Option<Ipv6Addr>,
}

const VALUES: &[&str] = &[
    "--provider",
    "--hostname",
    "--token-file",
    "--server",
    "--username",
    "--zone-id",
    "--interface",
    "--ip-url",
    "--ipv6-interface",
    "--interval",
];

pub fn ddns(args: &[String]) -> Result<(), String> {
    let (args, flags) = crate::take_flags(args, &["--allow-private", "--allow-http"])?;
    let (pos, opts) = crate::options(&args, VALUES)?;
    if !pos.is_empty() {
        return Err(crate::usage());
    }
    let config = config(
        &opts,
        flags.contains("--allow-private"),
        flags.contains("--allow-http"),
    )?;
    let interval = match opts.get("--interval") {
        None => None,
        Some(s) => Some(
            s.parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("--interval: expected seconds, not {s}"))?,
        ),
    };
    let client = ruix_store::http_client_builder()
        .timeout(Duration::from_secs(30))
        .user_agent("ruix-ddns")
        .build()
        .map_err(|e| e.to_string())?;
    let mut published: Option<Addresses> = None;
    loop {
        match current_addresses(&client, &config) {
            Ok(now) if published.as_ref() != Some(&now) => match update(&client, &config, &now) {
                Ok(()) => {
                    eprintln!("ruix ddns: {} -> {}", config.hostname, describe(&now));
                    published = Some(now);
                }
                Err(e) if interval.is_none() => return Err(e),
                Err(e) => eprintln!("ruix ddns: updating {}: {e}", config.hostname),
            },
            Ok(_) => {}
            Err(e) if interval.is_none() => return Err(e),
            Err(e) => eprintln!("ruix ddns: {e}"),
        }
        match interval {
            None => return Ok(()),
            Some(seconds) => std::thread::sleep(Duration::from_secs(seconds)),
        }
    }
}

fn config(
    opts: &BTreeMap<String, String>,
    allow_private: bool,
    allow_http: bool,
) -> Result<Config, String> {
    let need = |name: &str| {
        opts.get(name)
            .cloned()
            .ok_or_else(|| format!("ruix ddns needs {name}"))
    };
    let hostname = need("--hostname")?;
    if hostname.is_empty()
        || !hostname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(format!("--hostname: not a DNS name: {hostname}"));
    }
    let token_file = need("--token-file")?;
    let token = std::fs::read_to_string(&token_file)
        .map_err(|e| format!("{token_file}: {e}"))?
        .trim()
        .to_owned();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err(format!("{token_file}: expected one token"));
    }
    let provider = match need("--provider")?.as_str() {
        "desec" => Provider::Desec,
        "cloudflare" => Provider::Cloudflare {
            zone: need("--zone-id")?,
        },
        "dyndns2" => Provider::Dyndns2 {
            server: need("--server")?.trim_end_matches('/').to_owned(),
            username: opts.get("--username").cloned().unwrap_or(hostname.clone()),
        },
        other => {
            return Err(format!(
                "--provider: expected desec, cloudflare or dyndns2, not {other}"
            ));
        }
    };
    let ip_url = opts.get("--ip-url").cloned();
    for url in [ip_url.as_deref(), provider_server(&provider)]
        .into_iter()
        .flatten()
    {
        check_url(url, allow_http)?;
    }
    Ok(Config {
        provider,
        hostname,
        token,
        interface: opts.get("--interface").cloned(),
        allow_private,
        ip_url,
        ipv6_interface: opts.get("--ipv6-interface").cloned(),
    })
}

fn provider_server(provider: &Provider) -> Option<&str> {
    match provider {
        Provider::Dyndns2 { server, .. } => Some(server),
        _ => None,
    }
}

fn check_url(url: &str, allow_http: bool) -> Result<(), String> {
    if url.starts_with("https://") || (allow_http && url.starts_with("http://")) {
        Ok(())
    } else if url.starts_with("http://") {
        Err(format!(
            "{url}: plain HTTP would send the token in clear (--allow-http only for tests)"
        ))
    } else {
        Err(format!("{url}: expected an https:// URL"))
    }
}

fn describe(a: &Addresses) -> String {
    let mut parts = Vec::new();
    if let Some(v4) = a.v4 {
        parts.push(v4.to_string());
    }
    if let Some(v6) = a.v6 {
        parts.push(v6.to_string());
    }
    parts.join(", ")
}

/// An address others can reach: not private, loopback, link-local,
/// shared (carrier-grade NAT), documentation or otherwise reserved.
pub fn is_public_v4(a: Ipv4Addr) -> bool {
    let [b0, b1, ..] = a.octets();
    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_unspecified()
        || a.is_broadcast()
        || a.is_documentation()
        || a.is_multicast()
        || (b0 == 100 && (64..128).contains(&b1))
        || b0 == 0
        || b0 >= 240)
}

/// A global unicast IPv6 address (2000::/3), not documentation.
pub fn is_global_v6(a: Ipv6Addr) -> bool {
    let s = a.segments();
    (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && s[1] == 0x0db8)
}

/// The addresses of interface `name`.
pub fn interface_addresses(name: &str) -> Result<Vec<IpAddr>, String> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list`, freed below with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(format!("getifaddrs: {}", std::io::Error::last_os_error()));
    }
    let mut out = Vec::new();
    let mut found = false;
    let mut cursor = list;
    while !cursor.is_null() {
        // SAFETY: a node of the list getifaddrs returned.
        let entry = unsafe { &*cursor };
        cursor = entry.ifa_next;
        // SAFETY: ifa_name is a NUL-terminated string.
        let ifname = unsafe { CStr::from_ptr(entry.ifa_name) };
        if ifname.to_bytes() != name.as_bytes() {
            continue;
        }
        found = true;
        if entry.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: ifa_addr points at a sockaddr whose family says its type.
        unsafe {
            match (*entry.ifa_addr).sa_family as i32 {
                libc::AF_INET => {
                    let sin = &*(entry.ifa_addr as *const libc::sockaddr_in);
                    out.push(IpAddr::V4(Ipv4Addr::from(u32::from_be(
                        sin.sin_addr.s_addr,
                    ))));
                }
                libc::AF_INET6 => {
                    let sin6 = &*(entry.ifa_addr as *const libc::sockaddr_in6);
                    out.push(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)));
                }
                _ => {}
            }
        }
    }
    // SAFETY: the list getifaddrs allocated.
    unsafe { libc::freeifaddrs(list) };
    if !found {
        return Err(format!("no interface {name}"));
    }
    Ok(out)
}

/// The address in an echo service's answer: the whole body, or its
/// `ip=` line (Cloudflare's /cdn-cgi/trace).
pub fn parse_echo(body: &str) -> Option<IpAddr> {
    let line = body
        .lines()
        .find_map(|l| l.strip_prefix("ip="))
        .unwrap_or(body);
    line.trim().parse().ok()
}

fn default_ip_url(provider: &Provider) -> Option<&'static str> {
    match provider {
        Provider::Desec => Some("https://checkipv4.dedyn.io/"),
        Provider::Cloudflare { .. } => Some("https://1.1.1.1/cdn-cgi/trace"),
        Provider::Dyndns2 { .. } => None,
    }
}

fn current_addresses(
    client: &reqwest::blocking::Client,
    config: &Config,
) -> Result<Addresses, String> {
    let mut v4 = None;
    if let Some(interface) = &config.interface {
        v4 = interface_addresses(interface)?
            .into_iter()
            .find_map(|a| match a {
                IpAddr::V4(a) if config.allow_private || is_public_v4(a) => Some(a),
                _ => None,
            });
    }
    if v4.is_none() {
        let url = config
            .ip_url
            .as_deref()
            .or(default_ip_url(&config.provider))
            .ok_or_else(|| match &config.interface {
                Some(i) => format!("{i} has no public IPv4 address, and no --ip-url is given"),
                None => "give --interface or --ip-url".to_owned(),
            })?;
        let body = client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.text())
            .map_err(|e| format!("{url}: {e}"))?;
        v4 = match parse_echo(&body) {
            Some(IpAddr::V4(a)) => Some(a),
            _ => return Err(format!("{url}: no IPv4 address in its answer")),
        };
    }
    let v6 = match &config.ipv6_interface {
        None => None,
        Some(interface) => interface_addresses(interface)?
            .into_iter()
            .find_map(|a| match a {
                IpAddr::V6(a) if is_global_v6(a) => Some(a),
                _ => None,
            }),
    };
    Ok(Addresses { v4, v6 })
}

/// The update request of a provider without a JSON API: its URL and the
/// value of its Authorization header.
pub fn update_request(config: &Config, a: &Addresses) -> Option<(String, String)> {
    use base64::Engine;
    let v4 = a.v4.map(|x| x.to_string());
    let v6 = a.v6.map(|x| x.to_string());
    match &config.provider {
        Provider::Desec => {
            let mut url = format!("https://update.dedyn.io/?hostname={}", config.hostname);
            // An address left out keeps its record (deSEC would otherwise
            // take the request's own address, or remove the AAAA record).
            url.push_str(&format!("&myipv4={}", v4.as_deref().unwrap_or("preserve")));
            url.push_str(&format!("&myipv6={}", v6.as_deref().unwrap_or("preserve")));
            Some((url, format!("Token {}", config.token)))
        }
        Provider::Dyndns2 { server, username } => {
            let ips: Vec<String> = [v4, v6].into_iter().flatten().collect();
            let url = format!(
                "{server}/nic/update?hostname={}&myip={}",
                config.hostname,
                ips.join(",")
            );
            let basic = base64::engine::general_purpose::STANDARD
                .encode(format!("{username}:{}", config.token));
            Some((url, format!("Basic {basic}")))
        }
        Provider::Cloudflare { .. } => None,
    }
}

/// A dyndns2 answer: `good` and `nochg` succeed, anything else is the
/// provider's error code.
pub fn check_dyndns_answer(body: &str) -> Result<(), String> {
    let word = body.split_whitespace().next().unwrap_or("");
    match word {
        "good" | "nochg" => Ok(()),
        "" => Err("empty answer".into()),
        other => Err(format!("the provider answered {other}")),
    }
}

fn update(
    client: &reqwest::blocking::Client,
    config: &Config,
    a: &Addresses,
) -> Result<(), String> {
    if let Provider::Cloudflare { zone } = &config.provider {
        return update_cloudflare(client, config, zone, a);
    }
    let (url, auth) = update_request(config, a).expect("a URL-based provider");
    let response = client
        .get(&url)
        .header("Authorization", auth)
        .send()
        .map_err(|e| e.to_string())?;
    let status = response.status();
    let body = response.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", body.trim()));
    }
    match config.provider {
        Provider::Dyndns2 { .. } => check_dyndns_answer(&body),
        _ => Ok(()),
    }
}

fn update_cloudflare(
    client: &reqwest::blocking::Client,
    config: &Config,
    zone: &str,
    a: &Addresses,
) -> Result<(), String> {
    let api = format!("https://api.cloudflare.com/client/v4/zones/{zone}/dns_records");
    let records = [
        ("A", a.v4.map(|x| x.to_string())),
        ("AAAA", a.v6.map(|x| x.to_string())),
    ];
    for (kind, address) in records {
        let Some(address) = address else { continue };
        let found: serde_json::Value = client
            .get(&api)
            .query(&[("type", kind), ("name", config.hostname.as_str())])
            .bearer_auth(&config.token)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| format!("listing {kind} records: {e}"))?;
        let id = found["result"][0]["id"].as_str().ok_or_else(|| {
            format!(
                "no {kind} record {} in zone {zone}: create it once in Cloudflare",
                config.hostname
            )
        })?;
        let answer: serde_json::Value = client
            .patch(format!("{api}/{id}"))
            .bearer_auth(&config.token)
            .json(&serde_json::json!({ "content": address }))
            .send()
            .and_then(|r| r.json())
            .map_err(|e| format!("updating the {kind} record: {e}"))?;
        if answer["success"] != serde_json::Value::Bool(true) {
            return Err(format!(
                "Cloudflare refused the update: {}",
                answer["errors"]
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn config(provider: Provider) -> Config {
        Config {
            provider,
            hostname: "vpn.example.org".into(),
            token: "secret".into(),
            interface: None,
            allow_private: false,
            ip_url: None,
            ipv6_interface: None,
        }
    }

    #[test]
    fn classifies_addresses() {
        assert!(is_public_v4("203.0.114.7".parse().unwrap()));
        assert!(is_public_v4("8.8.8.8".parse().unwrap()));
        for private in [
            "192.168.2.10",
            "10.1.2.3",
            "172.16.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "192.0.2.1",
        ] {
            assert!(!is_public_v4(private.parse().unwrap()), "{private}");
        }
        assert!(is_global_v6("2607:f2c0::1".parse().unwrap()));
        assert!(!is_global_v6("fe80::1".parse().unwrap()));
        assert!(!is_global_v6("fd00::1".parse().unwrap()));
        assert!(!is_global_v6("2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn parses_echo_answers() {
        assert_eq!(
            parse_echo("203.0.114.7\n"),
            Some("203.0.114.7".parse().unwrap())
        );
        assert_eq!(
            parse_echo("fl=1\nh=1.1.1.1\nip=203.0.114.7\nts=1\n"),
            Some("203.0.114.7".parse().unwrap())
        );
        assert_eq!(parse_echo("<html>"), None);
    }

    #[test]
    fn builds_update_requests() {
        let a = Addresses {
            v4: Some("203.0.114.7".parse().unwrap()),
            v6: None,
        };
        let (url, auth) = update_request(&config(Provider::Desec), &a).unwrap();
        assert_eq!(
            url,
            "https://update.dedyn.io/?hostname=vpn.example.org&myipv4=203.0.114.7&myipv6=preserve"
        );
        assert_eq!(auth, "Token secret");
        let dyn2 = config(Provider::Dyndns2 {
            server: "https://dyn.example".into(),
            username: "me".into(),
        });
        let both = Addresses {
            v4: a.v4,
            v6: Some("2607:f2c0::1".parse().unwrap()),
        };
        let (url, auth) = update_request(&dyn2, &both).unwrap();
        assert_eq!(
            url,
            "https://dyn.example/nic/update?hostname=vpn.example.org&myip=203.0.114.7,2607:f2c0::1"
        );
        assert_eq!(auth, "Basic bWU6c2VjcmV0");
        assert!(check_dyndns_answer("good 203.0.114.7").is_ok());
        assert!(check_dyndns_answer("nochg").is_ok());
        assert_eq!(
            check_dyndns_answer("badauth").unwrap_err(),
            "the provider answered badauth"
        );
    }

    #[test]
    fn refuses_plain_http_unless_allowed() {
        assert!(check_url("https://x", false).is_ok());
        assert!(
            check_url("http://x", false)
                .unwrap_err()
                .contains("in clear")
        );
        assert!(check_url("http://x", true).is_ok());
        assert!(check_url("ftp://x", true).is_err());
    }

    #[test]
    fn loopback_interface_has_an_address() {
        let found = interface_addresses("lo").unwrap();
        assert!(found.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(interface_addresses("no-such-interface0").is_err());
    }

    #[test]
    fn updates_a_dyndns2_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                lines.push(line.trim_end().to_owned());
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\ngood 192.168.2.10")
                .unwrap();
            lines
        });
        let mut c = config(Provider::Dyndns2 {
            server: format!("http://{addr}"),
            username: "vpn.example.org".into(),
        });
        c.interface = Some("lo".into());
        c.allow_private = true;
        let client = ruix_store::http_client_builder().build().unwrap();
        let now = current_addresses(&client, &c).unwrap();
        assert_eq!(now.v4, Some(Ipv4Addr::LOCALHOST));
        update(&client, &c, &now).unwrap();
        let lines = server.join().unwrap();
        assert_eq!(
            lines[0],
            "GET /nic/update?hostname=vpn.example.org&myip=127.0.0.1 HTTP/1.1"
        );
        assert!(lines.iter().any(|l| {
            l.eq_ignore_ascii_case("authorization: Basic dnBuLmV4YW1wbGUub3JnOnNlY3JldA==")
        }));
    }
}

//! `ruix wireguard` (Phase 25): keys and configurations for WireGuard
//! interfaces declared with `wireguard-service-type`.
//!
//! - `keypair` writes an interface's private key into a secrets directory
//!   (the layout `ruix deploy --secrets` sends to `/run/secrets`) and
//!   prints its public key.
//! - `peer` makes a device's key pair and a static preshared key (the
//!   post-quantum protection for devices that cannot run Rosenpass, such
//!   as phones), writes the device's WireGuard configuration, puts the
//!   preshared key in the secrets directory, and prints the
//!   `wireguard-peer` to declare, with a QR code of the configuration for
//!   phone apps on request.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub fn wireguard(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("keypair") => keypair(&args[1..]),
        Some("peer") => peer(&args[1..]),
        Some("watch") => crate::endpoints::watch(&args[1..]),
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage: ruix wireguard keypair --secrets <directory> --interface <name>\n       \
     ruix wireguard peer <name> --secrets <directory> --interface <name> --address <address/prefix>[,...] \
     --endpoint <host:port> [--server-public-key <key>] [--allowed-ips <networks>] [--dns <servers>] \
     [--keepalive <seconds>] [--out <directory>] [--qr]\n       \
     ruix wireguard watch <interface> --wg <wg> [--interval <seconds>] [--stale <seconds>] \
     [--peer <public-key> <host:port>]... [--rosenpass <service> <host:port>]..."
        .to_string()
}

/// Options given as `--name value` pairs, and flags.
struct Options {
    values: Vec<(String, String)>,
    flags: Vec<String>,
    positional: Vec<String>,
}

impl Options {
    fn parse(args: &[String], with_values: &[&str], flags: &[&str]) -> Result<Self, String> {
        let mut out = Options {
            values: Vec::new(),
            flags: Vec::new(),
            positional: Vec::new(),
        };
        let mut i = 0;
        while i < args.len() {
            let arg = &args[i];
            if let Some(name) = arg.strip_prefix("--") {
                if with_values.contains(&name) {
                    let value = args
                        .get(i + 1)
                        .ok_or_else(|| format!("--{name} needs a value\n{}", usage()))?;
                    if out.values.iter().any(|(n, _)| n == name) {
                        return Err(format!("--{name} given twice"));
                    }
                    out.values.push((name.to_string(), value.clone()));
                    i += 2;
                    continue;
                }
                if flags.contains(&name) {
                    out.flags.push(name.to_string());
                    i += 1;
                    continue;
                }
                return Err(format!("unknown option {arg}\n{}", usage()));
            }
            out.positional.push(arg.clone());
            i += 1;
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn require(&self, name: &str) -> Result<&str, String> {
        self.get(name)
            .ok_or_else(|| format!("--{name} is required\n{}", usage()))
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
}

/// Names that become file names and Steel strings: letters, digits, `-`,
/// `_` and `.`, not starting with `.`.
fn check_name(what: &str, name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{what} {name:?}: use letters, digits, '-', '_' and '.'"
        ))
    }
}

/// Write `contents` to a new file readable only by its owner; refuses to
/// replace an existing file (keys are not overwritten by accident).
fn write_private(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!("{} already exists; not replacing it", path.display())
            } else {
                format!("{}: {e}", path.display())
            }
        })?;
    file.write_all(contents.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn encode(key: &[u8; 32]) -> String {
    STANDARD.encode(key)
}

/// A WireGuard key in base64: 32 bytes.
pub fn decode_key(what: &str, text: &str) -> Result<[u8; 32], String> {
    let bytes = STANDARD
        .decode(text.trim())
        .map_err(|_| format!("{what} is not base64"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{what} is not a 32-byte WireGuard key"))
}

fn interface_key_path(secrets: &Path, interface: &str) -> PathBuf {
    secrets.join("wireguard").join(format!("{interface}.key"))
}

fn keypair(args: &[String]) -> Result<(), String> {
    let opts = Options::parse(args, &["secrets", "interface"], &[])?;
    if !opts.positional.is_empty() {
        return Err(usage());
    }
    let interface = opts.require("interface")?;
    check_name("interface", interface)?;
    let path = interface_key_path(Path::new(opts.require("secrets")?), interface);
    let secret = ruix_crypto::wireguard::generate_secret().map_err(|e| e.to_string())?;
    write_private(&path, &format!("{}\n", encode(&secret)))?;
    eprintln!(
        "wrote {} (send it with ruix deploy --secrets)",
        path.display()
    );
    println!("{}", encode(&ruix_crypto::wireguard::public_key(&secret)));
    Ok(())
}

/// The address a device has inside the tunnel, as the server's allowed
/// IPs: the host itself (/32 or /128).
pub fn host_route(address: &str) -> Result<String, String> {
    let host = address.split('/').next().unwrap_or("");
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        Ok(format!("{host}/32"))
    } else if host.parse::<std::net::Ipv6Addr>().is_ok() {
        Ok(format!("{host}/128"))
    } else {
        Err(format!("--address {address:?} is not an IP address"))
    }
}

fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// The device's configuration (wg-quick format, which phone apps import).
#[allow(clippy::too_many_arguments)]
pub fn device_config(
    secret: &str,
    addresses: &[String],
    dns: &[String],
    server_public: &str,
    preshared: &str,
    endpoint: &str,
    allowed_ips: &[String],
    keepalive: Option<u32>,
) -> String {
    let mut out = String::from("[Interface]\n");
    out += &format!("PrivateKey = {secret}\n");
    out += &format!("Address = {}\n", addresses.join(", "));
    if !dns.is_empty() {
        out += &format!("DNS = {}\n", dns.join(", "));
    }
    out += "\n[Peer]\n";
    out += &format!("PublicKey = {server_public}\n");
    out += &format!("PresharedKey = {preshared}\n");
    out += &format!("Endpoint = {endpoint}\n");
    out += &format!("AllowedIPs = {}\n", allowed_ips.join(", "));
    if let Some(k) = keepalive {
        out += &format!("PersistentKeepalive = {k}\n");
    }
    out
}

/// The `wireguard-peer` declaration for the server's operating system.
pub fn peer_declaration(name: &str, public: &str, routes: &[String]) -> String {
    let routes: Vec<String> = routes.iter().map(|r| format!("\"{r}\"")).collect();
    format!(
        "(wireguard-peer \"{name}\" \"{public}\" (list {}) (preshared-key))",
        routes.join(" ")
    )
}

/// A QR code for a terminal: black modules on white (whatever the
/// terminal's colours), two rows per line.
pub fn qr_for_terminal(text: &str) -> Result<String, String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::L)
        .map_err(|e| format!("QR code: {e}"))?;
    let image = code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Dark)
        .light_color(Dense1x2::Light)
        .quiet_zone(true)
        .build();
    Ok(image
        .lines()
        .map(|line| format!("\x1b[30;47m{line}\x1b[0m\n"))
        .collect())
}

fn peer(args: &[String]) -> Result<(), String> {
    let opts = Options::parse(
        args,
        &[
            "secrets",
            "interface",
            "address",
            "endpoint",
            "server-public-key",
            "allowed-ips",
            "dns",
            "keepalive",
            "out",
        ],
        &["qr"],
    )?;
    let [name] = opts.positional.as_slice() else {
        return Err(usage());
    };
    check_name("peer name", name)?;
    let interface = opts.require("interface")?;
    check_name("interface", interface)?;
    let secrets = Path::new(opts.require("secrets")?);
    let addresses = split_list(opts.require("address")?);
    if addresses.is_empty() {
        return Err("--address needs at least one address".to_string());
    }
    let routes = addresses
        .iter()
        .map(|a| host_route(a))
        .collect::<Result<Vec<_>, _>>()?;
    let endpoint = opts.require("endpoint")?;
    if !endpoint.contains(':') {
        return Err(format!("--endpoint {endpoint:?}: expected host:port"));
    }
    let server_public = match opts.get("server-public-key") {
        Some(key) => encode(&decode_key("--server-public-key", key)?),
        None => {
            let path = interface_key_path(secrets, interface);
            let text = fs::read_to_string(&path).map_err(|e| {
                format!(
                    "{}: {e} (give --server-public-key, or make the interface's key with ruix wireguard keypair)",
                    path.display()
                )
            })?;
            encode(&ruix_crypto::wireguard::public_key(&decode_key(
                &path.display().to_string(),
                &text,
            )?))
        }
    };
    let allowed_ips = split_list(opts.get("allowed-ips").unwrap_or("0.0.0.0/0, ::/0"));
    let dns = split_list(opts.get("dns").unwrap_or(""));
    let keepalive = match opts.get("keepalive") {
        Some(k) => Some(
            k.parse::<u32>()
                .map_err(|_| format!("--keepalive {k:?} is not a number of seconds"))?,
        ),
        None => None,
    };

    let secret = ruix_crypto::wireguard::generate_secret().map_err(|e| e.to_string())?;
    let public = encode(&ruix_crypto::wireguard::public_key(&secret));
    let preshared =
        encode(&ruix_crypto::wireguard::generate_preshared().map_err(|e| e.to_string())?);
    let config = device_config(
        &encode(&secret),
        &addresses,
        &dns,
        &server_public,
        &preshared,
        endpoint,
        &allowed_ips,
        keepalive,
    );

    let psk_path = secrets
        .join("wireguard")
        .join(interface)
        .join(format!("{name}.psk"));
    let conf_path = Path::new(opts.get("out").unwrap_or(".")).join(format!("{name}.conf"));
    // Both files are new: check before writing either.
    for path in [&psk_path, &conf_path] {
        if path.exists() {
            return Err(format!(
                "{} already exists; not replacing it",
                path.display()
            ));
        }
    }
    write_private(&psk_path, &format!("{preshared}\n"))?;
    write_private(&conf_path, &config)?;
    eprintln!(
        "wrote {} (the device's configuration: its private key is only there)",
        conf_path.display()
    );
    eprintln!(
        "wrote {} (the preshared key: send it with ruix deploy --secrets)",
        psk_path.display()
    );
    eprintln!("declare this peer in {interface}'s wireguard-interface:");
    println!("{}", peer_declaration(name, &public, &routes));
    if opts.flag("qr") {
        eprintln!("scan with the WireGuard app (the code holds the device's private key):");
        print!("{}", qr_for_terminal(&config)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_routes_are_single_addresses() {
        assert_eq!(host_route("10.8.0.2/24").unwrap(), "10.8.0.2/32");
        assert_eq!(host_route("10.8.0.2").unwrap(), "10.8.0.2/32");
        assert_eq!(host_route("fd00::2/64").unwrap(), "fd00::2/128");
        assert!(host_route("phone").is_err());
    }

    #[test]
    fn keys_must_be_32_bytes_of_base64() {
        assert!(decode_key("k", &STANDARD.encode([1u8; 32])).is_ok());
        assert!(decode_key("k", &STANDARD.encode([1u8; 31])).is_err());
        assert!(decode_key("k", "not base64!").is_err());
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("peer name", "phone-1").is_ok());
        assert!(check_name("peer name", "../x").is_err());
        assert!(check_name("peer name", "a b").is_err());
        assert!(check_name("peer name", "").is_err());
    }

    #[test]
    fn device_config_and_declaration() {
        let conf = device_config(
            "SECRET",
            &["10.8.0.2/32".to_string()],
            &["10.8.0.1".to_string()],
            "SERVER",
            "PSK",
            "vpn.example.org:51820",
            &["0.0.0.0/0".to_string(), "::/0".to_string()],
            Some(25),
        );
        assert_eq!(
            conf,
            "[Interface]\nPrivateKey = SECRET\nAddress = 10.8.0.2/32\nDNS = 10.8.0.1\n\n\
             [Peer]\nPublicKey = SERVER\nPresharedKey = PSK\nEndpoint = vpn.example.org:51820\n\
             AllowedIPs = 0.0.0.0/0, ::/0\nPersistentKeepalive = 25\n"
        );
        assert_eq!(
            peer_declaration("phone", "PUB", &["10.8.0.2/32".to_string()]),
            "(wireguard-peer \"phone\" \"PUB\" (list \"10.8.0.2/32\") (preshared-key))"
        );
        assert!(qr_for_terminal(&conf).unwrap().contains('\u{2588}'));
    }

    #[test]
    fn peer_writes_files_and_refuses_to_replace_them() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = dir.path().join("secrets");
        let s = |v: &str| v.to_string();
        keypair(&[
            s("--secrets"),
            secrets.display().to_string(),
            s("--interface"),
            s("wg0"),
        ])
        .unwrap();
        let key = secrets.join("wireguard/wg0.key");
        let mode = fs::metadata(&key).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );
        // The interface's key is never replaced.
        assert!(
            keypair(&[
                s("--secrets"),
                secrets.display().to_string(),
                s("--interface"),
                s("wg0"),
            ])
            .is_err()
        );
        let args = vec![
            s("phone"),
            s("--secrets"),
            secrets.display().to_string(),
            s("--interface"),
            s("wg0"),
            s("--address"),
            s("10.8.0.2/32"),
            s("--endpoint"),
            s("vpn.example.org:51820"),
            s("--out"),
            dir.path().display().to_string(),
        ];
        peer(&args).unwrap();
        let conf = fs::read_to_string(dir.path().join("phone.conf")).unwrap();
        let server = ruix_crypto::wireguard::public_key(
            &decode_key("key", &fs::read_to_string(&key).unwrap()).unwrap(),
        );
        assert!(conf.contains(&format!("PublicKey = {}\n", encode(&server))));
        let psk = fs::read_to_string(secrets.join("wireguard/wg0/phone.psk")).unwrap();
        assert!(conf.contains(&format!("PresharedKey = {}", psk.trim())));
        assert!(peer(&args).unwrap_err().contains("already exists"));
    }
}

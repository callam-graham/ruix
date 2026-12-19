//! `ruix wireguard watch` (Phase 25b): follow WireGuard peers named by host
//! name, ruix's version of wireguard-tools' `reresolve-dns.sh`, run by
//! `wireguard-service-type` for an interface with such peers.
//!
//!   ruix wireguard watch <interface> --wg <wg> [--interval S] [--stale S]
//!       [--peer <public-key> <host:port>]... [--rosenpass <service> <host:port>]...
//!
//! WireGuard looks a host name up only when it is given, so a peer whose
//! address changes (a router behind an ISP's changing address, found by
//! dynamic DNS) is lost. Every `--interval` seconds (30), each `--peer`
//! without a handshake in the last `--stale` seconds (135: a working
//! tunnel shakes hands every two minutes) is looked up again, and its
//! endpoint changed when it is none of the addresses found. A peer that
//! answers is left alone: WireGuard follows peers that move by itself.
//! The interface comes up without these endpoints, so it does not wait
//! for DNS: the first round sets them.
//!
//! Rosenpass also looks its peers up once, at start (and stops if it
//! cannot), so each `--rosenpass` service is restarted (through
//! `steelman`'s control socket) when its peer's addresses change, or when
//! it has stopped and its peer can be found.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, ToSocketAddrs};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CONTROL_SOCKET: &str = "/run/ruix/ctl.sock";

#[derive(Debug, PartialEq, Eq)]
pub struct Watch {
    pub interface: String,
    pub wg: String,
    pub interval: u64,
    pub stale: u64,
    pub peers: Vec<(String, String)>,
    pub rosenpass: Vec<(String, String)>,
}

fn usage() -> String {
    "usage: ruix wireguard watch <interface> --wg <wg> [--interval <seconds>] [--stale <seconds>] \
     [--peer <public-key> <host:port>]... [--rosenpass <service> <host:port>]..."
        .into()
}

pub fn parse(args: &[String]) -> Result<Watch, String> {
    let mut w = Watch {
        interface: String::new(),
        wg: String::new(),
        interval: 30,
        stale: 135,
        peers: Vec::new(),
        rosenpass: Vec::new(),
    };
    let mut i = 0;
    let value = |i: usize| args.get(i).cloned().ok_or_else(usage);
    let seconds = |s: String| {
        s.parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("expected seconds, not {s}"))
    };
    while i < args.len() {
        match args[i].as_str() {
            "--wg" => w.wg = value(i + 1)?,
            "--interval" => w.interval = seconds(value(i + 1)?)?,
            "--stale" => w.stale = seconds(value(i + 1)?)?,
            "--peer" => {
                w.peers.push((value(i + 1)?, value(i + 2)?));
                i += 1;
            }
            "--rosenpass" => {
                w.rosenpass.push((value(i + 1)?, value(i + 2)?));
                i += 1;
            }
            a if a.starts_with("--") => return Err(format!("unknown option {a}\n{}", usage())),
            a if w.interface.is_empty() => {
                w.interface = a.to_owned();
                i += 1;
                continue;
            }
            _ => return Err(usage()),
        }
        i += 2;
    }
    if w.interface.is_empty() || w.wg.is_empty() {
        return Err(usage());
    }
    for (_, endpoint) in w.peers.iter().chain(&w.rosenpass) {
        if !endpoint.contains(':') {
            return Err(format!("{endpoint}: expected host:port"));
        }
    }
    Ok(w)
}

/// `wg show <interface> <field>` output: public key → value.
pub fn parse_table(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('\t')?;
            Some((k.to_owned(), v.trim().to_owned()))
        })
        .collect()
}

/// The endpoint to set for a peer: none while it shook hands within
/// `stale` seconds of `now`, or while its endpoint is one of `found`.
pub fn new_endpoint(
    handshake: u64,
    now: u64,
    stale: u64,
    current: Option<&str>,
    found: &[SocketAddr],
) -> Option<SocketAddr> {
    if handshake != 0 && now.saturating_sub(handshake) < stale {
        return None;
    }
    let current: Option<SocketAddr> = current.and_then(|c| c.parse().ok());
    if current.is_some_and(|c| found.contains(&c)) {
        return None;
    }
    // IPv4 first: the tunnel's other end is usually behind an IPv4 NAT.
    found
        .iter()
        .find(|a| a.is_ipv4())
        .or(found.first())
        .copied()
}

fn resolve(endpoint: &str) -> Result<Vec<SocketAddr>, String> {
    endpoint
        .to_socket_addrs()
        .map(|a| a.collect())
        .map_err(|e| format!("{endpoint}: {e}"))
}

fn wg_show(w: &Watch, field: &str) -> Result<BTreeMap<String, String>, String> {
    let out = Command::new(&w.wg)
        .args(["show", &w.interface, field])
        .output()
        .map_err(|e| format!("{}: {e}", w.wg))?;
    if !out.status.success() {
        return Err(format!(
            "wg show {} {field}: {}",
            w.interface,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(parse_table(&String::from_utf8_lossy(&out.stdout)))
}

/// One round for the WireGuard peers.
fn check_peers(w: &Watch) -> Result<(), String> {
    let handshakes = wg_show(w, "latest-handshakes")?;
    let endpoints = wg_show(w, "endpoints")?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for (key, endpoint) in &w.peers {
        let handshake = handshakes
            .get(key)
            .and_then(|t| t.parse().ok())
            .unwrap_or(0);
        if handshake != 0 && now.saturating_sub(handshake) < w.stale {
            continue;
        }
        let found = match resolve(endpoint) {
            Ok(found) => found,
            Err(e) => {
                eprintln!("ruix wireguard watch: {e}");
                continue;
            }
        };
        let current = endpoints.get(key).map(String::as_str);
        if let Some(address) = new_endpoint(handshake, now, w.stale, current, &found) {
            let status = Command::new(&w.wg)
                .args([
                    "set",
                    &w.interface,
                    "peer",
                    key,
                    "endpoint",
                    &address.to_string(),
                ])
                .status()
                .map_err(|e| format!("{}: {e}", w.wg))?;
            if status.success() {
                eprintln!(
                    "ruix wireguard watch: {} peer {key}: endpoint {endpoint} is now {address}",
                    w.interface
                );
            } else {
                eprintln!("ruix wireguard watch: wg set failed ({status})");
            }
        }
    }
    Ok(())
}

/// A service's state in `steelman`'s status listing.
pub fn service_state(status: &str, service: &str) -> Option<String> {
    status.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        (words.next() == Some(service)).then(|| words.next().unwrap_or("").to_owned())
    })
}

pub fn watch(args: &[String]) -> Result<(), String> {
    let w = parse(args)?;
    let mut known: BTreeMap<String, BTreeSet<SocketAddr>> = BTreeMap::new();
    loop {
        if let Err(e) = check_peers(&w) {
            eprintln!("ruix wireguard watch: {e}");
        }
        for (service, endpoint) in &w.rosenpass {
            let found: BTreeSet<SocketAddr> = match resolve(endpoint) {
                Ok(found) if !found.is_empty() => found.into_iter().collect(),
                Ok(_) => continue,
                Err(e) => {
                    eprintln!("ruix wireguard watch: {e}");
                    continue;
                }
            };
            let moved = known.get(service).is_some_and(|old| *old != found);
            let state = ruix_supervisor::control(CONTROL_SOCKET, "status")
                .ok()
                .and_then(|s| service_state(&s, service));
            let stopped = matches!(state.as_deref(), Some("GaveUp" | "StoppedFailed"));
            if moved || stopped {
                let why = if moved {
                    "its peer moved"
                } else {
                    "it had stopped"
                };
                match ruix_supervisor::control(CONTROL_SOCKET, &format!("restart {service}")) {
                    Ok(r) if r.starts_with("ok") => {
                        eprintln!("ruix wireguard watch: restarted {service} ({why}: {endpoint})")
                    }
                    Ok(r) => eprintln!("ruix wireguard watch: restart {service}: {}", r.trim()),
                    Err(e) => eprintln!("ruix wireguard watch: restart {service}: {e}"),
                }
            }
            known.insert(service.clone(), found);
        }
        std::thread::sleep(Duration::from_secs(w.interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_arguments() {
        let w = parse(&strings(&[
            "wg0",
            "--wg",
            "/x/wg",
            "--interval",
            "10",
            "--peer",
            "KEY=",
            "vpn.example.org:51820",
            "--rosenpass",
            "rosenpass-wg0",
            "vpn.example.org:9999",
        ]))
        .unwrap();
        assert_eq!(w.interface, "wg0");
        assert_eq!(w.interval, 10);
        assert_eq!(w.stale, 135);
        assert_eq!(
            w.peers,
            vec![("KEY=".into(), "vpn.example.org:51820".into())]
        );
        assert_eq!(
            w.rosenpass,
            vec![("rosenpass-wg0".into(), "vpn.example.org:9999".into())]
        );
        assert!(parse(&strings(&["wg0"])).is_err());
        assert!(parse(&strings(&["wg0", "--wg", "w", "--peer", "K"])).is_err());
        assert!(parse(&strings(&["wg0", "--wg", "w", "--peer", "K", "noport"])).is_err());
        assert!(parse(&strings(&["wg0", "--wg", "w", "--stale", "0"])).is_err());
    }

    #[test]
    fn reads_wg_tables() {
        let t = parse_table("AAA=\t1700000000\nBBB=\t0\n");
        assert_eq!(t["AAA="], "1700000000");
        assert_eq!(t["BBB="], "0");
        let e = parse_table("AAA=\t192.168.2.10:51820\nBBB=\t(none)\n");
        assert_eq!(e["BBB="], "(none)");
    }

    #[test]
    fn changes_only_stale_peers_whose_address_moved() {
        let old: SocketAddr = "192.168.2.10:51820".parse().unwrap();
        let new: SocketAddr = "192.168.2.20:51820".parse().unwrap();
        let v6: SocketAddr = "[2001:db8::1]:51820".parse().unwrap();
        // A recent handshake: left alone.
        assert_eq!(
            new_endpoint(1000, 1100, 135, Some("192.168.2.10:51820"), &[new]),
            None
        );
        // Stale, and DNS still names the same address.
        assert_eq!(
            new_endpoint(1000, 2000, 135, Some("192.168.2.10:51820"), &[old]),
            None
        );
        // Stale, moved.
        assert_eq!(
            new_endpoint(1000, 2000, 135, Some("192.168.2.10:51820"), &[new]),
            Some(new)
        );
        // Never shook hands, no endpoint yet: IPv4 first.
        assert_eq!(
            new_endpoint(0, 2000, 135, Some("(none)"), &[v6, new]),
            Some(new)
        );
        assert_eq!(new_endpoint(0, 2000, 135, None, &[v6]), Some(v6));
        assert_eq!(new_endpoint(0, 2000, 135, None, &[]), None);
    }

    #[test]
    fn reads_service_states() {
        let status =
            "networking Stopped restarts=0 failure=-\nrosenpass-wg0 GaveUp restarts=5 failure=x\n";
        assert_eq!(
            service_state(status, "rosenpass-wg0").as_deref(),
            Some("GaveUp")
        );
        assert_eq!(service_state(status, "rosenpass"), None);
    }
}

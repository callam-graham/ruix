//! ruix's network program; see the library. Subcommands:
//!   up FILE, down FILE         the links, addresses and routes of FILE
//!   dhcp INTERFACE [--no-dns]  take a DHCP lease and keep it
//!   show                       links, addresses and routes
//!   wireguard up INTERFACE [--address A/N]... [--route NET]...
//!   wireguard create INTERFACE, wireguard delete INTERFACE

use ruix_net::netlink::{Kind, Netlink, PROTO_STATIC, Route};
use ruix_net::{client, config, setup};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const STATE: &str = "/run/ruix/net";
const USAGE: &str = "usage: ruix-net up|down FILE
       ruix-net dhcp INTERFACE [--no-dns]
       ruix-net show
       ruix-net wireguard create|delete INTERFACE
       ruix-net wireguard up INTERFACE [--address A/N]... [--route NETWORK]...";

fn read(file: &str) -> Result<config::Config, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    config::parse(&text).map_err(|e| format!("{file}: {e}"))
}

fn run(args: &[&str]) -> Result<(), String> {
    let open = || Netlink::open().map_err(|e| format!("netlink: {e}"));
    let resolv_conf = Path::new(STATE).join("resolv.conf");
    match args {
        ["up", file] => setup::up(&mut open()?, &read(file)?, &resolv_conf),
        ["down", file] => {
            setup::down(&mut open()?, &read(file)?);
            Ok(())
        }
        ["dhcp", interface, rest @ ..] => {
            let dns = match rest {
                [] => true,
                ["--no-dns"] => false,
                _ => return Err(USAGE.into()),
            };
            client::run(client::Options {
                interface: (*interface).to_owned(),
                resolv_conf: dns.then_some(resolv_conf),
                state: Some(PathBuf::from(format!("{STATE}/lease-{interface}"))),
            })
        }
        ["show"] => {
            // A closed pipe (`ruix-net show | head`) is no error.
            let _ = std::io::stdout().write_all(setup::show(&mut open()?)?.as_bytes());
            Ok(())
        }
        ["wireguard", "create", name] => {
            let name = config::check_name(name)?;
            let mut net = open()?;
            net.delete(&name)
                .and_then(|()| net.create(&name, Kind::Wireguard))
                .map_err(|e| format!("{name}: {e}"))
        }
        ["wireguard", "delete", name] => open()?.delete(name).map_err(|e| format!("{name}: {e}")),
        ["wireguard", "up", name, rest @ ..] => {
            let mut net = open()?;
            let index = net.link(name).map_err(|e| e.to_string())?.index;
            let (options, []) = rest.as_chunks::<2>() else {
                return Err(USAGE.into());
            };
            let mut routes = Vec::new();
            for [option, value] in options {
                let (ip, prefix) = config::parse_network(value)?;
                match *option {
                    "--address" => net
                        .add_address(index, ip, prefix, None)
                        .map_err(|e| format!("{name}: {value}: {e}"))?,
                    "--route" => routes.push((ip, prefix)),
                    _ => return Err(USAGE.into()),
                }
            }
            net.set_up(index, true)
                .map_err(|e| format!("{name}: {e}"))?;
            for destination in routes {
                let route = Route {
                    destination: Some(destination),
                    gateway: None,
                    index,
                    protocol: PROTO_STATIC,
                };
                net.add_route(&route, true, false).map_err(|e| {
                    format!("{name}: route {}/{}: {e}", destination.0, destination.1)
                })?;
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-net: {e}");
            ExitCode::FAILURE
        }
    }
}

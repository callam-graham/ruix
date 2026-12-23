//! `ruix-net up` and `down`: bring the configured links to their state.

use crate::config::{Config, LinkKind};
use crate::netlink::{Kind, Link, Netlink, PROTO_STATIC, Route};
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How long to wait for an interface to appear (its driver may still be
/// starting).
const PATIENCE: Duration = Duration::from_secs(10);

fn wait_for(
    net: &mut Netlink,
    what: &str,
    matches: impl Fn(&Link) -> bool,
) -> Result<Link, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        let links = net.links().map_err(|e| format!("list interfaces: {e}"))?;
        if let Some(link) = links.into_iter().find(|l| matches(l)) {
            return Ok(link);
        }
        if Instant::now() > until {
            return Err(format!("no interface {what}"));
        }
        sleep(Duration::from_millis(200));
    }
}

fn mac_text(mac: &[u8]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Write resolv.conf in one step.
pub fn write_resolv_conf(path: &Path, servers: &[IpAddr]) -> io::Result<()> {
    let text: String = servers
        .iter()
        .map(|s| format!("nameserver {s}\n"))
        .collect();
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    fs::write(&new, text)?;
    fs::rename(&new, path)
}

fn sysctl(path: &str, value: &str) -> Result<(), String> {
    fs::write(format!("/proc/sys/net/{path}"), value).map_err(|e| format!("set {path}: {e}"))
}

pub fn up(net: &mut Netlink, config: &Config, resolv_conf: &Path) -> Result<(), String> {
    let lo = net.link("lo").map_err(|e| e.to_string())?;
    net.set_up(lo.index, true).map_err(|e| format!("lo: {e}"))?;
    if config.forwarding {
        sysctl("ipv4/ip_forward", "1")?;
        sysctl("ipv6/conf/all/forwarding", "1")?;
    }
    for link in &config.links {
        let name = &link.name;
        let LinkKind::Interface { mac } = &link.kind else {
            continue;
        };
        match mac {
            None => drop(wait_for(net, name, |l| l.name == *name)?),
            Some(mac) => {
                // VLANs and bridges share their parent's address: a link
                // already named so is preferred, then the one found first,
                // which is the oldest.
                let what = format!("has the MAC address {}", mac_text(mac));
                let found = wait_for(net, &what, |l| l.mac == mac)?;
                let named = net.link(name).is_ok_and(|l| l.mac == mac);
                if !named {
                    net.set_up(found.index, false)
                        .and_then(|()| net.rename(found.index, name))
                        .map_err(|e| format!("rename {} to {name}: {e}", found.name))?;
                }
            }
        }
    }
    // Bridges and VLANs are made anew: their ports and numbers may have
    // changed. Bridges first, since a VLAN may be on one.
    for link in &config.links {
        if let LinkKind::Bridge { members } = &link.kind {
            let at = |e: io::Error| format!("bridge {}: {e}", link.name);
            net.delete(&link.name).map_err(at)?;
            net.create(&link.name, Kind::Bridge).map_err(at)?;
            let bridge = net.link(&link.name).map_err(at)?;
            for member in members {
                let port = wait_for(net, member, |l| l.name == *member)?;
                net.set_master(port.index, bridge.index)
                    .and_then(|()| net.set_up(port.index, true))
                    .map_err(|e| format!("bridge {}: {member}: {e}", link.name))?;
            }
        }
    }
    for link in &config.links {
        if let LinkKind::Vlan { parent, id } = &link.kind {
            let at = |e: io::Error| format!("VLAN {}: {e}", link.name);
            net.delete(&link.name).map_err(at)?;
            let on = net.link(parent).map_err(at)?;
            let kind = Kind::Vlan {
                parent: on.index,
                id: *id,
            };
            net.create(&link.name, kind).map_err(at)?;
        }
    }
    for link in &config.links {
        let at = |e: io::Error| format!("{}: {e}", link.name);
        let index = net.link(&link.name).map_err(at)?.index;
        if let Some(mtu) = link.mtu {
            net.set_mtu(index, mtu).map_err(at)?;
        }
        // Addresses that stay are not taken away for a moment: a login
        // over the network survives `ruix deploy`. The DHCP client keeps
        // its own.
        for a in net.addresses().map_err(at)? {
            let kernels = a.address.is_ipv6() && a.scope == 253;
            let leased = link.dhcp && a.address.is_ipv4();
            let kept = link.addresses.contains(&(a.address, a.prefix));
            if a.index == index && !kernels && !leased && !kept {
                net.delete_address(&a).map_err(at)?;
            }
        }
        for (address, prefix) in &link.addresses {
            net.add_address(index, *address, *prefix, None)
                .map_err(|e| format!("{}: address {address}/{prefix}: {e}", link.name))?;
        }
        if config.forwarding && link.dhcp {
            // A forwarding machine ignores router advertisements unless
            // told otherwise.
            sysctl(&format!("ipv6/conf/{}/accept_ra", link.name), "2")?;
        }
        net.set_up(index, true).map_err(at)?;
    }
    for route in &config.routes {
        let wanted = Route {
            destination: route.destination,
            gateway: Some(route.gateway),
            index: 0,
            protocol: PROTO_STATIC,
        };
        net.add_route(&wanted, true, false).map_err(|e| {
            let to = match route.destination {
                Some((ip, prefix)) => format!("{ip}/{prefix}"),
                None => "default".into(),
            };
            format!("route {to} via {}: {e}", route.gateway)
        })?;
    }
    if !config.nameservers.is_empty() {
        write_resolv_conf(resolv_conf, &config.nameservers)
            .map_err(|e| format!("{}: {e}", resolv_conf.display()))?;
    }
    Ok(())
}

/// Undo `up` as far as possible; what is gone already is no error.
pub fn down(net: &mut Netlink, config: &Config) {
    for link in &config.links {
        let result = match link.kind {
            LinkKind::Interface { .. } => match net.link(&link.name) {
                Ok(l) => net
                    .flush(l.index, false)
                    .and_then(|()| net.set_up(l.index, false)),
                Err(_) => Ok(()),
            },
            _ => net.delete(&link.name),
        };
        if let Err(e) = result {
            eprintln!("ruix-net: {}: {e}", link.name);
        }
    }
}

/// The links with their addresses, then the main table's routes, for
/// people: `eth0 up 52:54:00:00:00:01`, `  address 10.0.2.15/24` and
/// `route default via 10.0.2.2 dev eth0`.
pub fn show(net: &mut Netlink) -> Result<String, String> {
    let fail = |e: io::Error| format!("netlink: {e}");
    let (links, addresses, routes) = (
        net.links().map_err(fail)?,
        net.addresses().map_err(fail)?,
        net.routes().map_err(fail)?,
    );
    let mut text = String::new();
    for link in &links {
        let state = if link.up { "up" } else { "down" };
        let mac = mac_text(&link.mac);
        text += format!("{} {state} {mac}", link.name).trim_end();
        text.push('\n');
        for a in addresses.iter().filter(|a| a.index == link.index) {
            text += &format!("  address {}/{}\n", a.address, a.prefix);
        }
    }
    for route in &routes {
        text += "route ";
        text += &match route.destination {
            Some((ip, prefix)) => format!("{ip}/{prefix}"),
            None => "default".to_owned(),
        };
        if let Some(gateway) = route.gateway {
            text += &format!(" via {gateway}");
        }
        if let Some(link) = links.iter().find(|l| l.index == route.index) {
            text += &format!(" dev {}", link.name);
        }
        text.push('\n');
    }
    Ok(text)
}

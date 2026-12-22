//! The networking service's configuration file, which ruix's service types
//! write: one statement a line, words separated by spaces, `#` comments.
//!
//! ```text
//! forwarding                      forward IPv4 and IPv6
//! interface wan 52:54:00:00:00:01 an interface, named by its MAC address
//! interface eth0                  an interface with the kernel's name
//! bridge br0 lan1 lan2            a bridge and its ports
//! vlan iot lan 20                 a VLAN, its parent and its number
//! mtu lan 9000
//! address lan 192.168.10.1/24
//! dhcp wan                        its address comes from `ruix-net dhcp`
//! route 10.9.0.0/16 192.168.10.254
//! nameserver 127.0.0.1
//! ```

use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Interface { mac: Option<[u8; 6]> },
    Bridge { members: Vec<String> },
    Vlan { parent: String, id: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkConfig {
    pub name: String,
    pub kind: LinkKind,
    pub mtu: Option<u32>,
    pub addresses: Vec<(IpAddr, u8)>,
    pub dhcp: bool,
}

/// A default route has no destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteConfig {
    pub destination: Option<(IpAddr, u8)>,
    pub gateway: IpAddr,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub forwarding: bool,
    pub links: Vec<LinkConfig>,
    pub routes: Vec<RouteConfig>,
    pub nameservers: Vec<IpAddr>,
}

pub fn parse_ip(text: &str) -> Result<IpAddr, String> {
    text.parse()
        .map_err(|_| format!("{text}: not an IP address"))
}

/// `address/prefix`; without a prefix, a single address.
pub fn parse_network(text: &str) -> Result<(IpAddr, u8), String> {
    let (address, prefix) = match text.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (text, None),
    };
    let address = parse_ip(address)?;
    let full = crate::netlink::full_prefix(address);
    let prefix = match prefix {
        None => full,
        Some(p) => p
            .parse()
            .ok()
            .filter(|p| *p <= full)
            .ok_or_else(|| format!("{text}: bad prefix length"))?,
    };
    Ok((address, prefix))
}

/// An interface name the kernel accepts (and which is no path).
pub fn check_name(name: &str) -> Result<String, String> {
    let ok = (1..=15).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'/' && b != b':');
    if ok {
        Ok(name.to_owned())
    } else {
        Err(format!("{name}: not an interface name"))
    }
}

fn parse_mac(text: &str) -> Result<[u8; 6], String> {
    let parts: Option<Vec<u8>> = text
        .split(':')
        .map(|p| {
            u8::from_str_radix(p, 16)
                .ok()
                .filter(|_| p.len() == 2 && !p.starts_with('+'))
        })
        .collect();
    parts
        .and_then(|p| p.try_into().ok())
        .ok_or_else(|| format!("{text}: not a MAC address"))
}

pub fn parse(text: &str) -> Result<Config, String> {
    let mut config = Config::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("");
        let words: Vec<&str> = line.split_whitespace().collect();
        statement(&mut config, &words).map_err(|e| format!("line {}: {e}", n + 1))?;
    }
    Ok(config)
}

fn statement(config: &mut Config, words: &[&str]) -> Result<(), String> {
    fn add(config: &mut Config, name: &str, kind: LinkKind) -> Result<(), String> {
        let name = check_name(name)?;
        if config.links.iter().any(|l| l.name == name) {
            return Err(format!("{name} is declared twice"));
        }
        config.links.push(LinkConfig {
            name,
            kind,
            mtu: None,
            addresses: Vec::new(),
            dhcp: false,
        });
        Ok(())
    }
    fn find<'a>(config: &'a mut Config, name: &str) -> Result<&'a mut LinkConfig, String> {
        config
            .links
            .iter_mut()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("{name} is not declared above"))
    }
    match words {
        [] => {}
        ["forwarding"] => config.forwarding = true,
        ["interface", name] => add(config, name, LinkKind::Interface { mac: None })?,
        ["interface", name, mac] => {
            let mac = Some(parse_mac(mac)?);
            add(config, name, LinkKind::Interface { mac })?
        }
        ["bridge", name, members @ ..] => {
            let members = members
                .iter()
                .map(|m| check_name(m))
                .collect::<Result<_, _>>()?;
            add(config, name, LinkKind::Bridge { members })?
        }
        ["vlan", name, parent, id] => {
            let id = id
                .parse()
                .ok()
                .filter(|i| (1..=4094).contains(i))
                .ok_or_else(|| format!("{id}: not a VLAN number (1 to 4094)"))?;
            let parent = check_name(parent)?;
            add(config, name, LinkKind::Vlan { parent, id })?
        }
        ["mtu", name, mtu] => {
            let mtu = mtu.parse().map_err(|_| format!("{mtu}: not an MTU"))?;
            find(config, name)?.mtu = Some(mtu);
        }
        ["address", name, address] => {
            let address = parse_network(address)?;
            find(config, name)?.addresses.push(address);
        }
        ["dhcp", name] => find(config, name)?.dhcp = true,
        ["route", destination, gateway] => {
            let gateway = parse_ip(gateway)?;
            let destination = match *destination {
                "default" => None,
                d => Some(parse_network(d)?),
            };
            if destination.is_some_and(|d| d.0.is_ipv4() != gateway.is_ipv4()) {
                return Err("the gateway is of another address family".into());
            }
            config.routes.push(RouteConfig {
                destination,
                gateway,
            });
        }
        ["nameserver", ip] => config.nameservers.push(parse_ip(ip)?),
        [word, ..] => return Err(format!("{word}: unknown statement or wrong arguments")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_routers_configuration_is_read() {
        let c = parse(
            "# a router\nforwarding\ninterface wan 52:54:00:00:00:01\ndhcp wan\n\
             interface lan\nmtu lan 9000\naddress lan 192.168.10.1/24\naddress lan fd00::1/64\n\
             vlan iot lan 20\nbridge br0 lan1 lan2\nroute 10.9.0.0/16 192.168.10.254\n\
             route default 192.168.10.9 # out\nnameserver 127.0.0.1\n",
        )
        .unwrap();
        assert!(c.forwarding && c.links[0].dhcp);
        assert_eq!(
            c.links[0].kind,
            LinkKind::Interface {
                mac: Some([0x52, 0x54, 0, 0, 0, 1])
            }
        );
        assert_eq!(c.links[1].addresses.len(), 2);
        assert_eq!(c.links[1].mtu, Some(9000));
        assert_eq!(
            c.links[2].kind,
            LinkKind::Vlan {
                parent: "lan".into(),
                id: 20
            }
        );
        assert_eq!(c.routes[1].destination, None);
        assert_eq!(c.nameservers.len(), 1);
    }

    #[test]
    fn mistakes_are_refused_with_their_line() {
        for bad in [
            "interface a/b",
            "interface averyveryverylongname",
            "interface wan 52:54:00:00:00",
            "interface a\ninterface a",
            "address lan 10.0.0.1/24",
            "interface lan\naddress lan 10.0.0.1/33",
            "vlan a b 4095",
            "route 10.0.0.0/8 fd00::1",
            "nameserver example.org",
            "frobnicate",
        ] {
            let error = parse(bad).unwrap_err();
            assert!(error.starts_with("line "), "{bad}: {error}");
        }
    }
}

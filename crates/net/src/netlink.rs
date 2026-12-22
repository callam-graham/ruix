//! The part of rtnetlink ruix needs: links, addresses and routes.

use std::io;
use std::net::IpAddr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

// linux/if_link.h, if_addr.h, rtnetlink.h and if_arp.h.
const IFLA_ADDRESS: u16 = 1;
const IFLA_IFNAME: u16 = 3;
const IFLA_MTU: u16 = 4;
const IFLA_LINK: u16 = 5;
const IFLA_MASTER: u16 = 10;
const IFLA_LINKINFO: u16 = 18;
const IFLA_NET_NS_FD: u16 = 28;
const IFLA_INFO_KIND: u16 = 1;
const IFLA_INFO_DATA: u16 = 2;
const IFLA_VLAN_ID: u16 = 1;
const VETH_INFO_PEER: u16 = 1;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_BROADCAST: u16 = 4;
const IFA_CACHEINFO: u16 = 6;
const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;
const RTA_GATEWAY: u16 = 5;
const RTNH_F_ONLINK: u32 = 4;
const NESTED: u16 = 0x8000;
const TYPE_MASK: u16 = 0x3fff;

/// Who made a route (RTPROT_*).
pub const PROTO_STATIC: u8 = 4;
pub const PROTO_DHCP: u8 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub index: u32,
    pub name: String,
    pub mac: Vec<u8>,
    pub up: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub index: u32,
    pub address: IpAddr,
    pub prefix: u8,
    /// RT_SCOPE_*: 253 is link-local.
    pub scope: u8,
}

/// A route of the main table; without a destination, a default route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub destination: Option<(IpAddr, u8)>,
    pub gateway: Option<IpAddr>,
    pub index: u32,
    pub protocol: u8,
}

/// What to create a link as.
pub enum Kind<'a> {
    Bridge,
    Vlan { parent: u32, id: u16 },
    Wireguard,
    Veth { peer: &'a str },
}

/// A netlink message being built: its family header, then attributes.
#[derive(Default)]
struct Body(Vec<u8>);

impl Body {
    fn pad(&mut self) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
    }
    fn attr(&mut self, kind: u16, data: &[u8]) {
        self.pad();
        let len = u16::try_from(data.len() + 4).expect("attribute fits");
        self.0.extend(len.to_ne_bytes());
        self.0.extend(kind.to_ne_bytes());
        self.0.extend(data);
        self.pad();
    }
    fn text(&mut self, kind: u16, text: &str) {
        let mut data = text.as_bytes().to_vec();
        data.push(0);
        self.attr(kind, &data);
    }
    fn nest(&mut self, kind: u16, inner: Body) {
        self.attr(kind | NESTED, &inner.0);
    }
    fn ifinfo(index: u32, flags: u32, change: u32) -> Body {
        let mut b = Vec::from([0u8; 4]); // family, padding, type
        b.extend(index.to_ne_bytes());
        b.extend(flags.to_ne_bytes());
        b.extend(change.to_ne_bytes());
        Body(b)
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// The attributes in `data`, up to the first malformed one.
fn attributes(mut data: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    while let (Some(len), Some(kind)) = (u16_at(data, 0), u16_at(data, 2)) {
        let len = len as usize;
        if len < 4 || len > data.len() {
            break;
        }
        out.push((kind & TYPE_MASK, &data[4..len]));
        data = &data[len.next_multiple_of(4).min(data.len())..];
    }
    out
}

fn ip_bytes(ip: IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(a) => a.octets().to_vec(),
        IpAddr::V6(a) => a.octets().to_vec(),
    }
}
fn ip_from(data: &[u8]) -> Option<IpAddr> {
    if let Ok(v4) = <[u8; 4]>::try_from(data) {
        return Some(IpAddr::from(v4));
    }
    <[u8; 16]>::try_from(data).ok().map(IpAddr::from)
}
fn family(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(_) => libc::AF_INET as u8,
        IpAddr::V6(_) => libc::AF_INET6 as u8,
    }
}
/// The highest prefix length of an address's family.
pub fn full_prefix(ip: IpAddr) -> u8 {
    if ip.is_ipv4() { 32 } else { 128 }
}

pub struct Netlink {
    fd: OwnedFd,
    seq: u32,
}

impl Netlink {
    pub fn open() -> io::Result<Self> {
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                libc::NETLINK_ROUTE,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            seq: 0,
        })
    }

    /// Send one request and collect what the kernel answers with, until
    /// its acknowledgement (or the end of a dump).
    fn request(&mut self, kind: u16, flags: i32, body: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.seq += 1;
        let flags = (flags | libc::NLM_F_REQUEST | libc::NLM_F_ACK) as u16;
        let mut message = Vec::with_capacity(16 + body.len());
        message.extend((16 + body.len() as u32).to_ne_bytes());
        message.extend(kind.to_ne_bytes());
        message.extend(flags.to_ne_bytes());
        message.extend(self.seq.to_ne_bytes());
        message.extend(0u32.to_ne_bytes());
        message.extend(body);
        // An unconnected netlink socket sends to the kernel (port 0).
        let sent = unsafe {
            libc::send(
                self.fd.as_raw_fd(),
                message.as_ptr().cast(),
                message.len(),
                0,
            )
        };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut found = Vec::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = unsafe {
                libc::recv(
                    self.fd.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    0,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            let mut data = &buffer[..n as usize];
            while let (Some(len), Some(kind), Some(seq)) =
                (u32_at(data, 0), u16_at(data, 4), u32_at(data, 8))
            {
                let len = len as usize;
                if len < 16 || len > data.len() {
                    break;
                }
                let payload = &data[16..len];
                if seq == self.seq {
                    match kind as i32 {
                        libc::NLMSG_ERROR | libc::NLMSG_DONE => {
                            let code = u32_at(payload, 0).unwrap_or(0) as i32;
                            return if code == 0 {
                                Ok(found)
                            } else {
                                Err(io::Error::from_raw_os_error(-code))
                            };
                        }
                        _ => found.push(payload.to_vec()),
                    }
                }
                data = &data[len.next_multiple_of(4).min(data.len())..];
            }
        }
    }

    pub fn links(&mut self) -> io::Result<Vec<Link>> {
        let messages = self.request(
            libc::RTM_GETLINK,
            libc::NLM_F_DUMP,
            &Body::ifinfo(0, 0, 0).0,
        )?;
        Ok(messages
            .iter()
            .filter_map(|m| {
                let attrs = attributes(m.get(16..)?);
                let name = attrs.iter().find(|(k, _)| *k == IFLA_IFNAME)?.1;
                Some(Link {
                    index: u32_at(m, 4)?,
                    name: String::from_utf8_lossy(name.strip_suffix(&[0]).unwrap_or(name))
                        .into_owned(),
                    mac: attrs
                        .iter()
                        .find(|(k, _)| *k == IFLA_ADDRESS)
                        .map(|(_, v)| v.to_vec())
                        .unwrap_or_default(),
                    up: u32_at(m, 8)? & libc::IFF_UP as u32 != 0,
                })
            })
            .collect())
    }

    pub fn link(&mut self, name: &str) -> io::Result<Link> {
        self.links()?
            .into_iter()
            .find(|l| l.name == name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no interface {name}")))
    }

    pub fn set_up(&mut self, index: u32, up: bool) -> io::Result<()> {
        let flag = libc::IFF_UP as u32;
        let body = Body::ifinfo(index, if up { flag } else { 0 }, flag);
        self.request(libc::RTM_NEWLINK, 0, &body.0).map(drop)
    }

    pub fn rename(&mut self, index: u32, name: &str) -> io::Result<()> {
        let mut body = Body::ifinfo(index, 0, 0);
        body.text(IFLA_IFNAME, name);
        self.request(libc::RTM_NEWLINK, 0, &body.0).map(drop)
    }

    pub fn set_mtu(&mut self, index: u32, mtu: u32) -> io::Result<()> {
        let mut body = Body::ifinfo(index, 0, 0);
        body.attr(IFLA_MTU, &mtu.to_ne_bytes());
        self.request(libc::RTM_NEWLINK, 0, &body.0).map(drop)
    }

    /// Make `index` a port of the bridge `master`.
    pub fn set_master(&mut self, index: u32, master: u32) -> io::Result<()> {
        let mut body = Body::ifinfo(index, 0, 0);
        body.attr(IFLA_MASTER, &master.to_ne_bytes());
        self.request(libc::RTM_NEWLINK, 0, &body.0).map(drop)
    }

    /// Move a link to the network namespace behind `namespace` (tests).
    #[doc(hidden)]
    pub fn move_to(&mut self, index: u32, namespace: &impl AsRawFd) -> io::Result<()> {
        let mut body = Body::ifinfo(index, 0, 0);
        body.attr(IFLA_NET_NS_FD, &namespace.as_raw_fd().to_ne_bytes());
        self.request(libc::RTM_NEWLINK, 0, &body.0).map(drop)
    }

    pub fn create(&mut self, name: &str, kind: Kind) -> io::Result<()> {
        let mut body = Body::ifinfo(0, 0, 0);
        body.text(IFLA_IFNAME, name);
        let mut info = Body::default();
        match kind {
            Kind::Bridge => info.text(IFLA_INFO_KIND, "bridge"),
            Kind::Wireguard => info.text(IFLA_INFO_KIND, "wireguard"),
            Kind::Vlan { parent, id } => {
                body.attr(IFLA_LINK, &parent.to_ne_bytes());
                info.text(IFLA_INFO_KIND, "vlan");
                let mut data = Body::default();
                data.attr(IFLA_VLAN_ID, &id.to_ne_bytes());
                info.nest(IFLA_INFO_DATA, data);
            }
            Kind::Veth { peer } => {
                info.text(IFLA_INFO_KIND, "veth");
                let mut other = Body::ifinfo(0, 0, 0);
                other.text(IFLA_IFNAME, peer);
                let mut data = Body::default();
                data.nest(VETH_INFO_PEER, other);
                info.nest(IFLA_INFO_DATA, data);
            }
        }
        body.nest(IFLA_LINKINFO, info);
        self.request(
            libc::RTM_NEWLINK,
            libc::NLM_F_CREATE | libc::NLM_F_EXCL,
            &body.0,
        )
        .map(drop)
    }

    /// Delete a link, if there is one of this name.
    pub fn delete(&mut self, name: &str) -> io::Result<()> {
        match self.link(name) {
            Ok(link) => self
                .request(libc::RTM_DELLINK, 0, &Body::ifinfo(link.index, 0, 0).0)
                .map(drop),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub fn addresses(&mut self) -> io::Result<Vec<Address>> {
        let messages = self.request(libc::RTM_GETADDR, libc::NLM_F_DUMP, &[0u8; 8])?;
        Ok(messages
            .iter()
            .filter_map(|m| {
                let attrs = attributes(m.get(8..)?);
                let find = |kind| attrs.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v);
                Some(Address {
                    index: u32_at(m, 4)?,
                    address: ip_from(find(IFA_LOCAL).or(find(IFA_ADDRESS))?)?,
                    prefix: m[1],
                    scope: m[3],
                })
            })
            .collect())
    }

    fn address_body(index: u32, address: IpAddr, prefix: u8) -> Body {
        let mut body = Body(vec![family(address), prefix, 0, 0]);
        body.0.extend(index.to_ne_bytes());
        let bytes = ip_bytes(address);
        body.attr(IFA_LOCAL, &bytes);
        body.attr(IFA_ADDRESS, &bytes);
        body
    }

    /// Add an address, or renew the lifetime of one that is there.
    /// `lifetime`: seconds after which the kernel removes it.
    pub fn add_address(
        &mut self,
        index: u32,
        address: IpAddr,
        prefix: u8,
        lifetime: Option<u32>,
    ) -> io::Result<()> {
        let mut body = Self::address_body(index, address, prefix);
        if let (IpAddr::V4(a), true) = (address, prefix < 31) {
            let broadcast = u32::from(a) | (u32::MAX >> prefix);
            body.attr(IFA_BROADCAST, &broadcast.to_be_bytes());
        }
        if let Some(seconds) = lifetime {
            let mut info = Vec::new();
            info.extend(seconds.to_ne_bytes()); // preferred
            info.extend(seconds.to_ne_bytes()); // valid
            info.extend([0u8; 8]); // when made and changed: the kernel's
            body.attr(IFA_CACHEINFO, &info);
        }
        self.request(
            libc::RTM_NEWADDR,
            libc::NLM_F_CREATE | libc::NLM_F_REPLACE,
            &body.0,
        )
        .map(drop)
    }

    pub fn delete_address(&mut self, a: &Address) -> io::Result<()> {
        let body = Self::address_body(a.index, a.address, a.prefix);
        self.request(libc::RTM_DELADDR, 0, &body.0).map(drop)
    }

    /// Remove a link's addresses, but not IPv6 link-local ones, which the
    /// kernel makes itself; only IPv4 ones with `only_v4`.
    pub fn flush(&mut self, index: u32, only_v4: bool) -> io::Result<()> {
        for a in self.addresses()? {
            let kernels = a.address.is_ipv6() && a.scope == 253;
            if a.index != index || kernels || (only_v4 && a.address.is_ipv6()) {
                continue;
            }
            match self.delete_address(&a) {
                // Deleting an address takes its secondary ones along.
                Err(e) if e.raw_os_error() == Some(libc::EADDRNOTAVAIL) => {}
                other => other?,
            }
        }
        Ok(())
    }

    /// The main table's routes.
    pub fn routes(&mut self) -> io::Result<Vec<Route>> {
        let messages = self.request(libc::RTM_GETROUTE, libc::NLM_F_DUMP, &[0u8; 12])?;
        Ok(messages
            .iter()
            .filter_map(|m| {
                if *m.get(4)? != libc::RT_TABLE_MAIN {
                    return None;
                }
                let attrs = attributes(m.get(12..)?);
                let find = |kind| attrs.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v);
                Some(Route {
                    destination: match find(RTA_DST) {
                        Some(d) => Some((ip_from(d)?, m[1])),
                        None => None,
                    },
                    gateway: find(RTA_GATEWAY).and_then(ip_from),
                    index: find(RTA_OIF).and_then(|v| u32_at(v, 0)).unwrap_or(0),
                    protocol: m[5],
                })
            })
            .collect())
    }

    fn route_body(route: &Route, onlink: bool) -> io::Result<Body> {
        let ip = route
            .destination
            .map(|d| d.0)
            .or(route.gateway)
            .ok_or_else(|| io::Error::other("a route needs a destination or a gateway"))?;
        let scope = if route.gateway.is_some() || ip.is_ipv6() {
            libc::RT_SCOPE_UNIVERSE
        } else {
            libc::RT_SCOPE_LINK
        };
        let mut body = Body(vec![
            family(ip),
            route.destination.map(|d| d.1).unwrap_or(0),
            0,
            0,
            libc::RT_TABLE_MAIN,
            route.protocol,
            scope,
            libc::RTN_UNICAST,
        ]);
        body.0
            .extend(if onlink { RTNH_F_ONLINK } else { 0 }.to_ne_bytes());
        if let Some((destination, _)) = route.destination {
            body.attr(RTA_DST, &ip_bytes(destination));
        }
        if let Some(gateway) = route.gateway {
            body.attr(RTA_GATEWAY, &ip_bytes(gateway));
        }
        if route.index != 0 {
            body.attr(RTA_OIF, &route.index.to_ne_bytes());
        }
        Ok(body)
    }

    /// Add a route; with `replace`, in place of one to the same
    /// destination. `onlink`: the gateway is reached directly although no
    /// address of the interface has it in its network.
    pub fn add_route(&mut self, route: &Route, replace: bool, onlink: bool) -> io::Result<()> {
        let how = if replace {
            libc::NLM_F_REPLACE
        } else {
            libc::NLM_F_EXCL
        };
        let body = Self::route_body(route, onlink)?;
        self.request(libc::RTM_NEWROUTE, libc::NLM_F_CREATE | how, &body.0)
            .map(drop)
    }

    pub fn delete_route(&mut self, route: &Route) -> io::Result<()> {
        let mut body = Self::route_body(route, false)?;
        // Any scope: RT_SCOPE_NOWHERE.
        body.0[6] = 255;
        self.request(libc::RTM_DELROUTE, 0, &body.0).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_padded_and_malformed_ones_end_the_list() {
        let mut body = Body::default();
        body.text(IFLA_IFNAME, "wan");
        body.attr(IFLA_MTU, &1500u32.to_ne_bytes());
        body.attr(9, &[1]);
        assert_eq!(body.0.len() % 4, 0);
        let found = attributes(&body.0);
        assert_eq!(found[0], (IFLA_IFNAME, &b"wan\0"[..]));
        assert_eq!(found[1].1, 1500u32.to_ne_bytes());
        assert_eq!(found[2], (9, &[1u8][..]));
        // A length past the end, or shorter than its own header.
        assert!(attributes(&[200, 0, 1, 0, 5]).is_empty());
        assert!(attributes(&[0, 0, 1, 0, 5]).is_empty());
    }
}

//! DHCPv4 messages (RFC 2131, 2132 and 3442). Everything a server sends is
//! untrusted: `parse_frame` and `Reply::lease` return `None` or an error
//! for whatever is not well formed, and never panic.

use std::net::Ipv4Addr;

pub const CLIENT_PORT: u16 = 68;
pub const SERVER_PORT: u16 = 67;
const COOKIE: [u8; 4] = [99, 130, 83, 99];

pub const DISCOVER: u8 = 1;
pub const OFFER: u8 = 2;
pub const REQUEST: u8 = 3;
pub const ACK: u8 = 5;
pub const NAK: u8 = 6;

const OPT_MASK: u8 = 1;
const OPT_ROUTER: u8 = 3;
const OPT_DNS: u8 = 6;
const OPT_REQUESTED: u8 = 50;
const OPT_LEASE: u8 = 51;
const OPT_OVERLOAD: u8 = 52;
const OPT_TYPE: u8 = 53;
const OPT_SERVER: u8 = 54;
const OPT_PARAMETERS: u8 = 55;
const OPT_MAX_SIZE: u8 = 57;
const OPT_T1: u8 = 58;
const OPT_T2: u8 = 59;
const OPT_CLIENT_ID: u8 = 61;
const OPT_ROUTES: u8 = 121;

/// A server may not make the client ask more often than this (seconds).
const SHORTEST_LEASE: u32 = 10;
/// How many of a server's DNS servers and routes are used.
const MOST: usize = 16;

/// What the client sends.
#[derive(Clone, Debug)]
pub struct Message {
    pub kind: u8,
    pub xid: u32,
    pub mac: [u8; 6],
    pub seconds: u16,
    /// The client's address, once it has one (renewing).
    pub ciaddr: Ipv4Addr,
    pub requested: Option<Ipv4Addr>,
    pub server: Option<Ipv4Addr>,
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut m = vec![1, 1, 6, 0]; // request, Ethernet, address length, hops
        m.extend(self.xid.to_be_bytes());
        m.extend(self.seconds.to_be_bytes());
        m.extend([0, 0]); // flags: answers may be unicast
        m.extend(self.ciaddr.octets());
        m.extend([0; 12]); // yiaddr, siaddr, giaddr
        m.extend(self.mac);
        m.extend([0; 10 + 64 + 128]); // chaddr's rest, sname, file
        m.extend(COOKIE);
        let mut option = |code: u8, data: &[u8]| {
            m.push(code);
            m.push(data.len() as u8);
            m.extend(data);
        };
        option(OPT_TYPE, &[self.kind]);
        let mut id = vec![1];
        id.extend(self.mac);
        option(OPT_CLIENT_ID, &id);
        if let Some(ip) = self.requested {
            option(OPT_REQUESTED, &ip.octets());
        }
        if let Some(ip) = self.server {
            option(OPT_SERVER, &ip.octets());
        }
        option(OPT_MAX_SIZE, &1472u16.to_be_bytes());
        // Classless routes before the router, as RFC 3442 asks.
        option(
            OPT_PARAMETERS,
            &[
                OPT_MASK, OPT_ROUTES, OPT_ROUTER, OPT_DNS, OPT_LEASE, OPT_T1, OPT_T2,
            ],
        );
        m.push(255);
        // Some servers and relays drop messages shorter than BOOTP's.
        m.resize(m.len().max(300), 0);
        m
    }
}

/// The Internet checksum, continued from `sum`.
fn checksum(data: &[u8], mut sum: u32) -> u32 {
    for pair in data.chunks(2) {
        sum += u32::from(pair[0]) << 8 | pair.get(1).copied().map(u32::from).unwrap_or(0);
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    sum
}

fn udp_sum(source: Ipv4Addr, to: Ipv4Addr, udp: &[u8]) -> u32 {
    let mut pseudo = Vec::with_capacity(12);
    pseudo.extend(source.octets());
    pseudo.extend(to.octets());
    pseudo.extend([0, 17]);
    pseudo.extend((udp.len() as u16).to_be_bytes());
    checksum(udp, checksum(&pseudo, 0))
}

/// An IPv4 packet holding `payload` as UDP.
pub fn frame(source: (Ipv4Addr, u16), to: (Ipv4Addr, u16), payload: &[u8]) -> Vec<u8> {
    let udp_length = 8 + payload.len();
    let mut udp = Vec::with_capacity(udp_length);
    udp.extend(source.1.to_be_bytes());
    udp.extend(to.1.to_be_bytes());
    udp.extend((udp_length as u16).to_be_bytes());
    udp.extend([0, 0]);
    udp.extend(payload);
    // A sum of 0 is sent as 0xffff: 0 means "no checksum".
    let sum = match !(udp_sum(source.0, to.0, &udp) as u16) {
        0 => 0xffff,
        s => s,
    };
    udp[6..8].copy_from_slice(&sum.to_be_bytes());
    let mut ip = vec![0x45, 0];
    ip.extend(((20 + udp_length) as u16).to_be_bytes());
    ip.extend([0, 0, 0x40, 0, 64, 17, 0, 0]); // no fragments, TTL 64, UDP
    ip.extend(source.0.octets());
    ip.extend(to.0.octets());
    let sum = !(checksum(&ip, 0) as u16);
    ip[10..12].copy_from_slice(&sum.to_be_bytes());
    ip.extend(udp);
    ip
}

/// The UDP payload of an IPv4 packet for the client's port, with the
/// sender's address. `verified`: whether the UDP checksum is final (it is
/// not for packets from the same machine, whose sum the network card would
/// have filled in).
pub fn parse_frame(packet: &[u8], verified: bool) -> Option<(Ipv4Addr, &[u8])> {
    let first = *packet.first()?;
    let header = usize::from(first & 15) * 4;
    let total = usize::from(u16::from_be_bytes([*packet.get(2)?, *packet.get(3)?]));
    if first >> 4 != 4 || header < 20 || total < header + 8 || total > packet.len() {
        return None;
    }
    let (ip, udp) = packet[..total].split_at(header);
    let fragment = u16::from_be_bytes([ip[6], ip[7]]) & 0x3fff != 0;
    if ip[9] != 17 || fragment || checksum(ip, 0) != 0xffff {
        return None;
    }
    let address = |at: usize| Ipv4Addr::new(ip[at], ip[at + 1], ip[at + 2], ip[at + 3]);
    let port = |at: usize| u16::from_be_bytes([udp[at], udp[at + 1]]);
    let length = usize::from(port(4));
    if port(0) != SERVER_PORT || port(2) != CLIENT_PORT || length < 8 || length > udp.len() {
        return None;
    }
    let udp = &udp[..length];
    if verified && port(6) != 0 && udp_sum(address(12), address(16), udp) != 0xffff {
        return None;
    }
    Some((address(12), &udp[8..]))
}

/// A server's message.
#[derive(Clone, Debug)]
pub struct Reply {
    pub kind: u8,
    pub xid: u32,
    pub mac: [u8; 6],
    pub yiaddr: Ipv4Addr,
    pub server: Option<Ipv4Addr>,
    options: Vec<(u8, Vec<u8>)>,
}

/// Options in `data`; one given several times is joined (RFC 3396).
fn read_options(mut data: &[u8], into: &mut Vec<(u8, Vec<u8>)>) -> Option<()> {
    loop {
        match *data.first()? {
            0 => data = &data[1..],
            255 => return Some(()),
            code => {
                let length = usize::from(*data.get(1)?);
                let value = data.get(2..2 + length)?;
                match into.iter_mut().find(|(c, _)| *c == code) {
                    Some((_, v)) => v.extend(value),
                    None => into.push((code, value.to_vec())),
                }
                data = &data[2 + length..];
            }
        }
    }
}

fn address(data: &[u8]) -> Option<Ipv4Addr> {
    Some(Ipv4Addr::from(<[u8; 4]>::try_from(data).ok()?))
}

/// Whether an address can be a machine's.
fn host(ip: &Ipv4Addr) -> bool {
    let first = ip.octets()[0];
    first != 0 && first != 127 && first < 224
}

impl Reply {
    pub fn parse(data: &[u8]) -> Option<Reply> {
        if data.len() < 240 || data[0] != 2 || data[1] != 1 || data[2] != 6 {
            return None;
        }
        if data[236..240] != COOKIE {
            return None;
        }
        let mut options = Vec::new();
        // An options field cut off before its end marker is refused.
        read_options(&data[240..], &mut options)?;
        let get = |options: &[(u8, Vec<u8>)], code| {
            options
                .iter()
                .find(|(c, _)| *c == code)
                .map(|(_, v)| v.clone())
        };
        // Options may go on in the file and server name fields.
        let overload = get(&options, OPT_OVERLOAD)
            .and_then(|v| v.first().copied())
            .unwrap_or(0);
        if overload & 1 != 0 {
            read_options(&data[108..236], &mut options)?;
        }
        if overload & 2 != 0 {
            read_options(&data[44..108], &mut options)?;
        }
        let kind = match get(&options, OPT_TYPE)?[..] {
            [k] => k,
            _ => return None,
        };
        Some(Reply {
            kind,
            xid: u32::from_be_bytes(data[4..8].try_into().ok()?),
            mac: data[28..34].try_into().ok()?,
            yiaddr: address(&data[16..20])?,
            server: get(&options, OPT_SERVER).and_then(|v| address(&v)),
            options,
        })
    }

    fn option(&self, code: u8) -> Option<&[u8]> {
        self.options
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, v)| v.as_slice())
    }

    fn seconds(&self, code: u8) -> Option<u32> {
        Some(u32::from_be_bytes(self.option(code)?.try_into().ok()?))
    }

    fn hosts(&self, code: u8) -> Vec<Ipv4Addr> {
        self.option(code)
            .unwrap_or(&[])
            .as_chunks::<4>()
            .0
            .iter()
            .map(|ip| Ipv4Addr::from(*ip))
            .filter(host)
            .take(MOST)
            .collect()
    }

    /// The lease an offer or acknowledgement describes.
    pub fn lease(&self) -> Result<Lease, String> {
        let ip = self.yiaddr;
        if !host(&ip) {
            return Err(format!("{ip} cannot be this machine's address"));
        }
        let server = self.server.ok_or("no server identifier")?;
        let prefix = match self.option(OPT_MASK) {
            None => 24,
            Some(m) => {
                let mask = u32::from(address(m).ok_or("bad subnet mask")?);
                if mask == 0 || mask.leading_ones() + mask.trailing_zeros() != 32 {
                    return Err("bad subnet mask".into());
                }
                mask.leading_ones() as u8
            }
        };
        let rest = u32::MAX.checked_shr(prefix.into()).unwrap_or(0);
        let own = u32::from(ip) & rest;
        if prefix < 31 && (own == 0 || own == rest) {
            return Err(format!("{ip}/{prefix} is a network's or broadcast address"));
        }
        let seconds = self
            .seconds(OPT_LEASE)
            .ok_or("no lease time")?
            .max(SHORTEST_LEASE);
        let t2 = self
            .seconds(OPT_T2)
            .filter(|t| *t < seconds)
            .unwrap_or((u64::from(seconds) * 7 / 8) as u32)
            .max(SHORTEST_LEASE / 2 + 1);
        let t1 = self
            .seconds(OPT_T1)
            .filter(|t| *t < t2)
            .unwrap_or((seconds / 2).min(t2 - 1))
            .max(SHORTEST_LEASE / 2);
        // With classless routes, the router option is ignored (RFC 3442).
        let routes = match self.option(OPT_ROUTES) {
            Some(data) => read_routes(data).ok_or("bad classless routes")?,
            None => self
                .hosts(OPT_ROUTER)
                .first()
                .filter(|r| **r != ip)
                .map(|r| vec![((Ipv4Addr::UNSPECIFIED, 0), Some(*r))])
                .unwrap_or_default(),
        };
        Ok(Lease {
            ip,
            prefix,
            server,
            seconds,
            t1,
            t2,
            routes,
            dns: self.hosts(OPT_DNS),
        })
    }
}

/// RFC 3442's routes: (destination, prefix length) and a gateway, or none
/// for one reached directly.
type Routes = Vec<((Ipv4Addr, u8), Option<Ipv4Addr>)>;

fn read_routes(mut data: &[u8]) -> Option<Routes> {
    let mut routes = Vec::new();
    while let Some((&prefix, rest)) = data.split_first() {
        let used = usize::from(prefix.div_ceil(8));
        if prefix > 32 || rest.len() < used + 4 {
            return None;
        }
        let mut octets = [0u8; 4];
        octets[..used].copy_from_slice(&rest[..used]);
        // The kernel refuses destinations with bits after the prefix.
        let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
        let destination = Ipv4Addr::from(u32::from_be_bytes(octets) & mask);
        let gateway = address(&rest[used..used + 4])?;
        let gateway = (!gateway.is_unspecified()).then_some(gateway);
        if gateway.is_none_or(|g| host(&g)) && routes.len() < MOST {
            routes.push(((destination, prefix), gateway));
        }
        data = &rest[used + 4..];
    }
    Some(routes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub server: Ipv4Addr,
    /// How long it lasts, and when to renew it (t1) and to ask any server
    /// (t2), in seconds.
    pub seconds: u32,
    pub t1: u32,
    pub t2: u32,
    pub routes: Routes,
    pub dns: Vec<Ipv4Addr>,
}

/// A server's message, for this file's and the client's tests.
#[doc(hidden)]
pub fn reply_bytes(
    kind: u8,
    xid: u32,
    mac: [u8; 6],
    yiaddr: Ipv4Addr,
    options: &[(u8, &[u8])],
) -> Vec<u8> {
    let mut m = vec![2, 1, 6, 0];
    m.extend(xid.to_be_bytes());
    m.extend([0; 8]);
    m.extend(yiaddr.octets());
    m.extend([0; 8]);
    m.extend(mac);
    m.extend([0; 202]);
    m.extend(COOKIE);
    m.extend([OPT_TYPE, 1, kind]);
    for (code, data) in options {
        m.extend([*code, data.len() as u8]);
        m.extend(*data);
    }
    m.push(255);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 6] = [2, 0, 0, 0, 0, 7];
    const SERVER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);

    fn ack(ip: [u8; 4], options: &[(u8, &[u8])]) -> Result<Lease, String> {
        let mut all: Vec<(u8, &[u8])> = vec![(OPT_SERVER, &[10, 0, 0, 1])];
        all.extend(options);
        let bytes = reply_bytes(ACK, 9, MAC, ip.into(), &all);
        Reply::parse(&bytes).expect("parses").lease()
    }
    const HOUR: (u8, &[u8]) = (OPT_LEASE, &[0, 0, 14, 16]);

    #[test]
    fn a_frame_carries_its_message_and_damage_is_noticed() {
        let request = Message {
            kind: DISCOVER,
            xid: 7,
            mac: MAC,
            seconds: 0,
            ciaddr: Ipv4Addr::UNSPECIFIED,
            requested: None,
            server: None,
        };
        let bytes = request.encode();
        assert!(bytes.len() >= 300);
        assert_eq!(&bytes[28..34], &MAC);
        let mut packet = frame((SERVER, 67), (Ipv4Addr::BROADCAST, 68), &bytes);
        assert_eq!(parse_frame(&packet, true), Some((SERVER, &bytes[..])));
        // Bytes after the packet (Ethernet's padding) are not part of it.
        packet.extend([0; 5]);
        assert_eq!(parse_frame(&packet, true).unwrap().1.len(), bytes.len());
        packet[60] ^= 1;
        assert_eq!(parse_frame(&packet, true), None);
        assert!(parse_frame(&packet, false).is_some());
        packet[8] ^= 1; // the IP header's own checksum
        assert_eq!(parse_frame(&packet, false), None);
        // From another port than a server's.
        let other = frame((SERVER, 1067), (Ipv4Addr::BROADCAST, 68), &bytes);
        assert_eq!(parse_frame(&other, true), None);
    }

    #[test]
    fn a_lease_is_read_with_its_times() {
        let lease = ack(
            [10, 0, 0, 5],
            &[
                HOUR,
                (OPT_MASK, &[255, 255, 254, 0]),
                (OPT_ROUTER, &[10, 0, 0, 1, 10, 0, 0, 2]),
                (OPT_DNS, &[1, 1, 1, 1, 127, 0, 0, 1, 9, 9, 9, 9]),
            ],
        )
        .unwrap();
        assert_eq!((lease.prefix, lease.seconds), (23, 3600));
        assert_eq!((lease.t1, lease.t2), (1800, 3150));
        assert_eq!(lease.routes, [((Ipv4Addr::UNSPECIFIED, 0), Some(SERVER))]);
        // This machine is no DNS server a lease may name.
        assert_eq!(lease.dns.len(), 2);
    }

    #[test]
    fn classless_routes_replace_the_router() {
        let routes = [
            0, 10, 0, 0, 3, // default
            22, 172, 16, 7, 10, 0, 0, 4, // bits after the prefix
            32, 169, 254, 169, 254, 0, 0, 0, 0, // reached directly
        ];
        let lease = ack(
            [10, 0, 0, 5],
            &[HOUR, (OPT_ROUTER, &[10, 0, 0, 1]), (OPT_ROUTES, &routes)],
        )
        .unwrap();
        assert_eq!(
            lease.routes,
            [
                ((Ipv4Addr::UNSPECIFIED, 0), Some(Ipv4Addr::new(10, 0, 0, 3))),
                (
                    (Ipv4Addr::new(172, 16, 4, 0), 22),
                    Some(Ipv4Addr::new(10, 0, 0, 4))
                ),
                ((Ipv4Addr::new(169, 254, 169, 254), 32), None),
            ]
        );
        assert!(ack([10, 0, 0, 5], &[HOUR, (OPT_ROUTES, &[33, 1])]).is_err());
    }

    #[test]
    fn unusable_leases_are_refused_and_short_ones_lengthened() {
        assert!(ack([127, 0, 0, 1], &[HOUR]).is_err());
        assert!(ack([0, 0, 0, 0], &[HOUR]).is_err());
        assert!(ack([239, 0, 0, 1], &[HOUR]).is_err());
        assert!(ack([10, 0, 0, 255], &[HOUR]).is_err());
        assert!(ack([10, 0, 0, 5], &[]).is_err());
        assert!(ack([10, 0, 0, 5], &[HOUR, (OPT_MASK, &[255, 0, 255, 0])]).is_err());
        assert!(ack([10, 0, 0, 5], &[HOUR, (OPT_MASK, &[0, 0, 0, 0])]).is_err());
        for (seconds, t1, t2) in [
            (0u32, 0u32, 0u32),
            (1, 1, 1),
            (u32::MAX, 9, 9),
            (60, 60, 60),
            (20, 0, 19),
        ] {
            let lease = ack(
                [10, 0, 0, 5],
                &[
                    (OPT_LEASE, &seconds.to_be_bytes()),
                    (OPT_T1, &t1.to_be_bytes()),
                    (OPT_T2, &t2.to_be_bytes()),
                ],
            )
            .unwrap();
            assert!(
                lease.t1 >= 5 && lease.t1 < lease.t2 && lease.t2 < lease.seconds,
                "{lease:?}"
            );
        }
    }

    /// Mutated, cut and random messages: refused or read, never a panic.
    #[test]
    fn hostile_messages_do_not_panic() {
        let good = reply_bytes(
            ACK,
            1,
            MAC,
            Ipv4Addr::new(10, 0, 0, 5),
            &[
                (OPT_SERVER, &[10, 0, 0, 1]),
                HOUR,
                (OPT_MASK, &[255, 255, 255, 0]),
                (OPT_OVERLOAD, &[3]),
                (OPT_ROUTES, &[24, 10, 1, 1, 10, 0, 0, 1]),
            ],
        );
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize
        };
        for _ in 0..200_000 {
            let mut m = good.clone();
            for _ in 0..random() % 6 {
                let start = if random() % 4 == 0 { 0 } else { 236 };
                let at = start + random() % (m.len() - start);
                m[at] = random() as u8;
            }
            if random() % 3 == 0 {
                m.truncate(random() % m.len());
            }
            if let Some(reply) = Reply::parse(&m) {
                let _ = reply.lease();
            }
            let mut packet = frame((SERVER, 67), (Ipv4Addr::BROADCAST, 68), &m);
            let at = random() % 28;
            packet[at] = random() as u8;
            packet.truncate(random() % (packet.len() + 1));
            parse_frame(&packet, false);
        }
    }
}

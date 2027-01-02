// Linux-only, single-process UDP test. The driver supplies the expected
// message size, as a stand-in for an ordered carrier.
use super::decisions::{credit, fragment, replay, valid_length};
use super::{
    counter::{Counter, Scratch},
    *,
};
use std::{
    net::UdpSocket,
    time::{Duration, Instant},
};
const CHUNK: usize = 1126;
const MAX: usize = 16411;
#[cfg(feature = "integrated")]
mod integrated;
struct Direction {
    key: Secret,
    prefix: Vec<u8>,
    sent: u64,
    high: u64,
    slots: [u64; 64],
    consumed: u64,
}
impl Direction {
    fn new(secret: &Secret, session: u64, server: bool) -> Self {
        let hash = Sha256::digest(context(session));
        let label = if server {
            b"server envelope"
        } else {
            b"client envelope"
        };
        let key = expand(&extract_key(&hash, &**secret), label, &hash);
        let mut prefix = vec![4; 34];
        prefix[..2].copy_from_slice(&[2, u8::from(server)]);
        prefix[18..26].copy_from_slice(&1u64.to_be_bytes());
        prefix[26..].copy_from_slice(&session.to_be_bytes());
        Self {
            key,
            prefix,
            sent: 0,
            high: 0,
            slots: [0; 64],
            consumed: 0,
        }
    }
    fn seal(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        if data.is_empty() || data.len() + self.prefix.len() + 40 > 1200 || self.sent >= 1 << 32 {
            return Err(());
        }
        self.sent += 1;
        let mut out = self.prefix.to_vec();
        out.extend(self.sent.to_be_bytes());
        out.extend(data);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*self.key).unwrap();
        mac.update(&out);
        out.extend(mac.finalize().into_bytes());
        Ok(out)
    }
    fn ingest(&mut self, packet: &[u8], batch: &mut Batch, now: Instant, current: bool) -> bool {
        if !current
            || now >= batch.deadline
            || !valid_length(packet.len())
            || packet[..34] != self.prefix
        {
            return false;
        }
        let n = u64::from_be_bytes(packet[34..42].try_into().unwrap());
        let Some(index) = fragment(batch.size, self.consumed, n, packet.len()) else {
            return false;
        };
        let (body, tag) = packet.split_at(packet.len() - 32);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*self.key).unwrap();
        mac.update(body);
        let slot = &mut self.slots[(n % 64) as usize];
        let (valid, high, seen) = replay(mac.verify_slice(tag).is_ok(), true, self.high, *slot, n);
        if !valid {
            return false;
        }
        *slot = seen;
        self.high = high;
        batch.parts[index] = Some(packet.to_vec());
        batch.received += 1;
        true
    }
}
struct Batch {
    size: usize,
    count: usize,
    received: usize,
    deadline: Instant,
    parts: [Option<Vec<u8>>; 15],
}
impl Batch {
    fn new(size: usize) -> Result<Self> {
        if !(1..=MAX).contains(&size) {
            return Err(());
        }
        Ok(Self {
            size,
            count: size.div_ceil(CHUNK),
            received: 0,
            deadline: Instant::now() + Duration::from_millis(300),
            parts: Default::default(),
        })
    }
}
#[derive(Default)]
struct Budget {
    credit: u64,
    confirmed: bool,
}
impl Budget {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.credit = credit(self.credit, n as u64, true, self.confirmed).ok_or(())?;
        Ok(())
    }
}

struct Lab<'a> {
    sockets: [UdpSocket; 2],
    dirs: Option<[Direction; 2]>,
    budget: Budget,
    session: u64,
    store: &'a Counter,
    case: String,
    committed: bool,
}
impl Lab<'_> {
    fn exchange_packets(
        &mut self,
        server: bool,
        packets: Vec<Vec<u8>>,
        size: usize,
    ) -> Result<Vec<Vec<u8>>> {
        let index = usize::from(server);
        let tx = &self.sockets[index];
        let rx = &self.sockets[1 - index];
        let mut batch = Batch::new(size)?;
        for p in packets {
            if server {
                if !self.committed {
                    return Err(());
                }
                self.budget.spend(p.len())?;
            }
            tx.send(&p).map_err(|_| ())?;
        }
        let mut buf = [0; 1201];
        let dir = &mut self.dirs.as_mut().ok_or(())?[index];
        for _ in 0..64 {
            let left = batch
                .deadline
                .checked_duration_since(Instant::now())
                .ok_or(())?;
            rx.set_read_timeout(Some(left)).map_err(|_| ())?;
            let n = rx.recv(&mut buf).map_err(|_| ())?;
            if !dir.ingest(
                &buf[..n],
                &mut batch,
                Instant::now(),
                self.case != "revoked",
            ) {
                continue;
            }
            if !server && !self.budget.confirmed {
                self.budget.credit = credit(self.budget.credit, n as u64, false, false).ok_or(())?;
            }
            if batch.received == batch.count {
                dir.consumed += batch.count as u64;
                return Ok(batch.parts.into_iter().flatten().collect());
            }
        }
        Err(())
    }
}
impl Route for Lab<'_> {
    fn session(&self) -> u64 {
        self.session
    }
    fn opening(&mut self, secret: &Secret, packets: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]> {
        let mut client = Direction::new(secret, self.session, false);
        client.sent = 2;
        self.dirs = Some([client, Direction::new(secret, self.session, true)]);
        let mut packets = Vec::from(packets);
        match self.case.as_str() {
            "altered" => packets[0][100] ^= 1,
            "partial" => {
                packets.pop();
            }
            "oversize" => packets[0].push(0),
            "reorder" => {
                packets.reverse();
                packets.insert(0, packets[0].clone());
            }
            _ => {}
        }
        self.exchange_packets(false, packets, 1251)?
            .try_into()
            .map_err(|_| ())
    }
    fn commit(&mut self) -> Result<()> {
        self.store.commit(self.session).map_err(|_| ())?;
        self.committed = true;
        Ok(())
    }
    fn deliver(&mut self, server: bool, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let dir = &mut self.dirs.as_mut().ok_or(())?[usize::from(server)];
        let mut packets = bytes
            .chunks(CHUNK)
            .map(|chunk| dir.seal(chunk))
            .collect::<Result<Vec<_>>>()?;
        if self.case == "reorder" {
            packets.reverse();
        }
        if self.case == "loss" && self.budget.confirmed {
            packets.remove(1);
        }
        let mut out = Vec::with_capacity(bytes.len());
        for p in self.exchange_packets(server, packets, bytes.len())? {
            out.extend_from_slice(&p[42..p.len() - 32]);
        }
        Ok(out)
    }
}

#[test]
fn unordered_fragments_and_reply_limit() {
    let mut d = Direction::new(&Secret::new([5; 32]), 1, false);
    let a = d.seal(&[1; CHUNK]).unwrap();
    let b = d.seal(&[2]).unwrap();
    let mut batch = Batch::new(CHUNK + 1).unwrap();
    assert!(!d.ingest(
        &a,
        &mut batch,
        Instant::now() + Duration::from_secs(1),
        true
    ));
    assert!(d.ingest(&b, &mut batch, Instant::now(), true));
    assert!(!d.ingest(&b, &mut batch, Instant::now(), true));
    assert_eq!(batch.received, 1);
    assert!(d.ingest(&a, &mut batch, Instant::now(), true));
    assert_eq!(batch.received, 2);
    let mut budget = Budget {
        credit: 1399,
        confirmed: false,
    };
    budget.spend(1303).unwrap();
    assert!(budget.spend(97).is_err());
    budget.spend(96).unwrap();
    assert!(budget.spend(1).is_err());
}

#[test]
#[ignore = "use network.py in a disposable network namespace"]
fn isolated_draft() {
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .count(),
        1
    );
    let case = std::env::var("DRAFT_CASE").unwrap();
    let root = Scratch::new();
    let provision = |role: &str| {
        let d = root.0.join(role);
        let w = root.0.join(format!("{role}-authority"));
        Counter::provision(&d, &w).unwrap();
        Counter::open(&d, &w).unwrap().commit(1).unwrap();
        Counter::open(&d, &w).unwrap()
    };
    let client = provision("client");
    let store = provision("server");
    let start = Instant::now();
    let session = client.reserve().unwrap();
    assert_eq!(session, 2);
    if case == "replay" {
        store.commit(session).unwrap();
    }
    let sockets = [41001, 41002].map(|port| UdpSocket::bind(("127.0.0.1", port)).unwrap());
    for i in 0..2 {
        sockets[i]
            .connect(sockets[1 - i].local_addr().unwrap())
            .unwrap();
    }
    let mut lab = Lab {
        sockets,
        dirs: None,
        budget: Budget::default(),
        session,
        store: &store,
        case: case.clone(),
        committed: false,
    };
    let outcome = execute(
        Fault::None,
        |b| getrandom::fill(b).map_err(|_| ()),
        &mut Run {
            observer: &mut |_, _| {},
            route: Some(&mut lab),
        },
    );
    if !matches!(case.as_str(), "clean" | "delay" | "reorder" | "loss") {
        assert!(outcome.is_err() && !lab.committed);
        assert_eq!(store.floor().unwrap(), if case == "replay" { 2 } else { 1 });
        return;
    }
    let (mut a, mut b) = outcome.unwrap();
    let elapsed = start.elapsed().as_micros();
    assert_eq!(store.floor().unwrap(), session);
    // M1 + M3 less M2 + M4. Duplicates earn no extra credit.
    assert_eq!(lab.budget.credit, 96);
    lab.budget.confirmed = true;
    if let Ok(name) = std::env::var("OWNED_CASE") {
        return owned::run(&mut lab, a, b, start, &name);
    }
    if case == "clean" && std::env::var_os("DRAFT_RELAY").is_some() {
        return stream(a, b);
    }
    let now = || 5 + start.elapsed().as_millis() as u64;
    if case == "loss" {
        let record = a.seal(now(), true, Some(&[0x57; 16384])).unwrap();
        assert!(lab.deliver(false, record).is_err());
        println!("handshake_us={elapsed} delivered=0");
        return;
    }
    for server in [false, true] {
        let (from, to) = if server {
            (&mut b, &mut a)
        } else {
            (&mut a, &mut b)
        };
        let data = [0x57; 16384];
        let frame = lab
            .deliver(server, from.seal(now(), true, Some(&data)).unwrap())
            .unwrap();
        assert_eq!(
            to.open(now(), true, &frame).unwrap().unwrap().as_slice(),
            data
        );
        let end = lab
            .deliver(server, from.seal(now(), true, None).unwrap())
            .unwrap();
        assert!(to.open(now(), true, &end).unwrap().is_none());
    }
    println!("handshake_us={elapsed} delivered=32768");
}

fn stream(mut client: Channel, mut server: Channel) {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("../delivery/target/release/compare");
    cmd.arg("draft-stream");
    if std::env::var_os("DRAFT_LOSS").is_some() {
        cmd.arg("loss");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tx = child.stdin.take().unwrap();
    let mut rx = child.stdout.take().unwrap();
    let start = Instant::now();
    let now = || 5 + start.elapsed().as_millis() as u64;
    let mut first = client.seal(now(), true, Some(b"x")).unwrap();
    tx.write_all(&first).unwrap();
    rx.read_exact(&mut first).unwrap();
    assert_eq!(
        server
            .open(now(), true, &first)
            .unwrap()
            .unwrap()
            .as_slice(),
        b"x"
    );
    let then = Instant::now();
    for batch in 0..8 {
        for i in 0..8 {
            let data = [batch * 8 + i; 16384];
            tx.write_all(&server.seal(now(), true, Some(&data)).unwrap())
                .unwrap();
        }
        for i in 0..8 {
            let mut frame = [0; 16411];
            rx.read_exact(&mut frame).unwrap();
            let data = client.open(now(), true, &frame).unwrap().unwrap();
            assert_eq!(data.as_slice(), [batch * 8 + i; 16384]);
        }
    }
    let elapsed = then.elapsed();
    for from in [true, false] {
        let mut end = if from { &mut server } else { &mut client }
            .seal(now(), true, None)
            .unwrap();
        tx.write_all(&end).unwrap();
        rx.read_exact(&mut end).unwrap();
        assert!(
            if !from { &mut server } else { &mut client }
                .open(now(), true, &end)
                .unwrap()
                .is_none()
        );
    }
    assert!(child.wait().unwrap().success());
    println!("verified_mib_s={:.3}", 1. / elapsed.as_secs_f64());
}

mod owned;
fn authenticate<'a>(
    lane: &mut Direction,
    p: &'a [u8],
    allowed: impl FnOnce(&[u8]) -> bool,
) -> Option<&'a [u8]> {
    let h = lane.prefix.len();
    if !valid_length(p.len()) || p.len() <= h + 40 || !p.starts_with(&lane.prefix) {
        return None;
    }
    let (body, tag) = p.split_at(p.len() - 32);
    let mut mac = Hmac::<Sha256>::new_from_slice(&*lane.key).ok()?;
    mac.update(body);
    mac.verify_slice(tag).ok()?;
    let n = u64::from_be_bytes(body[h..h + 8].try_into().ok()?);
    let raw = &body[h + 8..];
    if n > 1 << 32 || !allowed(raw) {
        return None;
    }
    let slot = &mut lane.slots[(n % 64) as usize];
    let (ok, high, seen) = replay(true, true, lane.high, *slot, n);
    if !ok {
        return None;
    }
    *slot = seen;
    lane.high = high;
    Some(raw)
}

// Connected, single-peer lab socket. Each flight uses the same authenticated
// datagram envelope and replay window as the independent UDP peers.
pub(super) struct FlightSocket {
    udp: UdpSocket,
    tx: Direction,
    rx: Direction,
}
impl FlightSocket {
    pub(super) fn scoped(
        udp: UdpSocket,
        installation: [u8; 16],
        secret: &Secret,
        id: [u8; 32],
        server: bool,
    ) -> Self {
        Self {
            udp,
            tx: owned::session::lane_for(installation, secret, id, server),
            rx: owned::session::lane_for(installation, secret, id, !server),
        }
    }

    pub(super) fn new(udp: UdpSocket, secret: &Secret, id: [u8; 32], server: bool) -> Self {
        Self {
            udp,
            tx: owned::session::lane(secret, id, server),
            rx: owned::session::lane(secret, id, !server),
        }
    }
    pub(super) fn send(&mut self, bytes: &[u8]) -> Result<()> {
        for part in bytes.chunks(1102) {
            let raw = self.tx.seal(part)?;
            if self.udp.send(&raw).map_err(|_| ())? != raw.len() {
                return Err(());
            }
        }
        Ok(())
    }
    pub(super) fn receive(&mut self, len: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(len);
        let mut packet = [0; 1201];
        while bytes.len() < len {
            let n = self.udp.recv(&mut packet).map_err(|_| ())?;
            let expected = (len - bytes.len()).min(1102);
            let part =
                authenticate(&mut self.rx, &packet[..n], |raw| raw.len() == expected).ok_or(())?;
            bytes.extend_from_slice(part);
        }
        Ok(bytes)
    }
}

impl FlightSocket {
    // One authenticated stream frame per datagram. A receive timeout lets
    // the sender run its retry timer without changing the stream deadline.
    pub(super) fn poll_frame(&mut self, len: usize) -> Result<Option<Vec<u8>>> {
        self.udp
            .set_read_timeout(Some(Duration::from_millis(5)))
            .map_err(|_| ())?;
        let mut buf = [0; 1201];
        let n = match self.udp.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None);
            }
            Err(_) => return Err(()),
        };
        Ok(authenticate(&mut self.rx, &buf[..n], |raw| {
            raw.len() == len || raw == b"done"
        })
        .map(Vec::from))
    }
}

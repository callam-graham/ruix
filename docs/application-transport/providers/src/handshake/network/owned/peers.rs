// Separate test processes. Only synthetic provisioning travels outside UDP.
use super::super::super::ordered::{adapt, congested, control_action, pace};
use super::*;
use ruix_transport::lifecycle::{Action, Attempt, Retries, Shutdown};
use std::io::{ErrorKind, Read};

struct Link {
    owner: Option<freshness::authority::Owner>,
    establishing: bool,
    udp: UdpSocket,
    tx: Direction,
    rx: Direction,
    start: Instant,
    fault: String,
    dropped: bool,
}
fn read(udp: &UdpSocket) -> Result<Option<Vec<u8>>> {
    let mut buf = [0; 1201];
    match udp.recv(&mut buf) {
        Ok(n) => Ok(Some(buf[..n].to_vec())),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
        _ => Err(()),
    }
}
// Validate the authenticated payload shape before committing replay state.
// The record layer still checks plaintext, sequence, tag and close state.
fn to_server(p: &[u8]) -> bool {
    matches!(
        (p.first(), p.len()),
        (Some(2), 17) | (Some(3), 28 | 34) | (Some(4), 33) | (Some(5), 34)
    )
}
fn to_client(p: &[u8]) -> bool {
    matches!(
        (p.first(), p.len()),
        (Some(1), 10..=1102) | (Some(3), 28) | (Some(4), 33)
    )
}

#[test]
fn shape_rejection_preserves_replay_slot() {
    let secret = Zeroizing::new([9; 32]);
    for (server, kind, size) in [
        (true, 1, 10),
        (true, 1, 1102),
        (false, 2, 17),
        (false, 3, 34),
        (false, 5, 34),
    ] {
        let mut tx = session::lane(&secret, [7; 32], server);
        let mut rx = session::lane(&secret, [7; 32], server);
        let before = (rx.high, rx.slots);
        let packet = tx.seal(&vec![kind; size]).unwrap();
        let right: fn(&[u8]) -> bool = if server { to_client } else { to_server };
        let wrong: fn(&[u8]) -> bool = if server { to_server } else { to_client };
        assert!(authenticate(&mut rx, &packet, wrong).is_none());
        assert_eq!(before, (rx.high, rx.slots));
        assert!(authenticate(&mut rx, &packet, right).is_some());
        assert!(authenticate(&mut rx, &packet, right).is_none());
    }
}

impl Link {
    fn current(&self) -> bool {
        self.owner.as_ref().is_none_or(|o| o.current())
            && (!self.establishing || self.start.elapsed() < Duration::from_secs(10))
    }
    // A deterministic admin event on the same thread as the grant owner.
    // There is no remote revocation command or public enrollment path.
    fn check(&mut self, point: &str) -> Result<()> {
        if self.fault.strip_prefix("revoke-") == Some(point)
            && let Some(owner) = self.owner.as_mut()
        {
            owner.revoke().map_err(|_| ())?;
            assert!(!owner.current());
            println!("revoked {point} {}", self.tx.sent);
        }
        self.current().then_some(()).ok_or(())
    }
    fn now(&self) -> u64 {
        5 + self.start.elapsed().as_millis() as u64
    }
    fn send(&mut self, data: &[u8], label: &str) -> Result<()> {
        self.check(label)?;
        let packet = self.tx.seal(data)?;
        if self.fault == "revoke-retry" && label == "data" && !self.dropped {
            self.dropped = true;
            return Ok(());
        }
        if label == "data"
            && let Some(size) = self.fault.strip_prefix("burst")
        {
            let n = u64::from_be_bytes(data[1..9].try_into().unwrap());
            if (400..400 + size.parse::<u64>().unwrap()).contains(&n) {
                println!("erased {n}");
                return Ok(());
            }
        }
        if !self.dropped && self.fault == label {
            self.dropped = true;
            println!("suppressed {label}");
            return Ok(());
        }
        if self.fault == "bad_tag" && self.establishing {
            let mut invalid = packet.clone();
            *invalid.last_mut().ok_or(())? ^= 1;
            self.udp.send(&invalid).map_err(|_| ())?;
            println!("invalid before {}", self.tx.sent);
        }
        self.udp.send(&packet).map_err(|_| ())?;
        Ok(())
    }
    fn poll(&mut self, allowed: impl FnOnce(&[u8]) -> bool) -> Result<Option<Vec<u8>>> {
        self.check("poll")?;
        if self.now() > 90000 {
            return Err(());
        }
        let Some(buf) = read(&self.udp)? else {
            return Ok(None);
        };
        self.check("receive")?;
        Ok(authenticate(&mut self.rx, &buf, allowed).map(Vec::from))
    }
    fn flight(&mut self, size: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let deadline =
            (Instant::now() + Duration::from_secs(2)).min(self.start + Duration::from_secs(10));
        while out.len() < size {
            // Invalid envelopes cannot reset the deadline or cancel the flight.
            let left = deadline.checked_duration_since(Instant::now()).ok_or(())?;
            self.udp.set_read_timeout(Some(left)).map_err(|_| ())?;
            let expected = (size - out.len()).min(1102);
            if let Some(chunk) = self.poll(|p| p.len() == expected)? {
                if Instant::now() >= deadline {
                    return Err(());
                }
                out.extend(chunk);
            }
        }
        Ok(out)
    }
}
fn coins<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    random(&mut |buf| getrandom::fill(buf).map_err(|_| ()))
}
fn setup(udp: UdpSocket, secret: Secret, server: bool, fault: String) -> Result<(Link, Channel)> {
    let start = Instant::now();
    let mut owner = server
        .then(|| freshness::authority::Owner::new(&secret))
        .transpose()
        .map_err(|_| ())?;
    let (id, opening) = if let Some(ledger) = owner.as_mut() {
        let pair = [read(&udp)?.ok_or(())?, read(&udp)?.ok_or(())?];
        second::admit(&secret, &pair, |id| {
            start.elapsed() < Duration::from_secs(10) && ledger.commit(id)
        })?
    } else {
        (*coins()?, Vec::new())
    };
    let mut link = Link {
        owner,
        establishing: true,
        udp,
        tx: session::lane(&secret, id, server),
        rx: session::lane(&secret, id, !server),
        start,
        fault,
        dropped: false,
    };
    link.check("admitted")?;
    let mut peer = Peer::new(!server, &secret, second::context(id));
    let hs = if server {
        let first = receive(&mut peer, 1, opening, None, Fault::None)?;
        link.check("kem")?;
        let (ct, ss) = selected::encapsulate(&first[32..1216], &coins()?)?;
        let y = coins()?;
        let mut m2 = coins::<32>()?.to_vec();
        m2.extend_from_slice(ct.as_slice());
        m2.extend(x25519(*y, X25519_BASEPOINT_BYTES));
        let hs = peer.extract(ss.as_slice(), y, &first[1216..])?;
        let mut budget = Budget {
            credit: 1447,
            confirmed: false,
        };
        for part in send(&mut peer, 2, &m2, Fault::None)?.chunks(1102) {
            budget.spend(part.len() + 98)?;
            link.send(part, "handshake")?;
        }
        let check = peer.finished(&hs, b"client finished");
        receive(&mut peer, 3, link.flight(35)?, Some(check), Fault::None)?;
        link.check("confirmed")?;
        let tag = peer
            .finished(&hs, b"server finished")
            .finalize()
            .into_bytes();
        budget.credit = credit(budget.credit, 133, false, false).ok_or(())?;
        budget.spend(133)?;
        link.send(&send(&mut peer, 4, &tag, Fault::None)?, "handshake")?;
        hs
    } else {
        let (dk, ek) = selected::generate(&coins()?);
        let x = coins()?;
        let mut m1 = coins::<32>()?.to_vec();
        m1.extend(ek);
        m1.extend(x25519(*x, X25519_BASEPOINT_BYTES));
        for p in second::packets(&secret, id, &send(&mut peer, 1, &m1, Fault::None)?) {
            link.udp.send(&p).map_err(|_| ())?;
        }
        let reply = receive(&mut peer, 2, link.flight(1155)?, None, Fault::None)?;
        let ss = selected::decapsulate(dk, &reply[32..1120])?;
        let hs = peer.extract(ss.as_slice(), x, &reply[1120..])?;
        let tag = peer
            .finished(&hs, b"client finished")
            .finalize()
            .into_bytes();
        link.send(&send(&mut peer, 3, &tag, Fault::None)?, "handshake")?;
        let check = peer.finished(&hs, b"server finished");
        receive(&mut peer, 4, link.flight(35)?, Some(check), Fault::None)?;
        hs
    };
    link.check("traffic")?;
    link.establishing = false;
    link.udp.set_nonblocking(true).map_err(|_| ())?;
    Ok((link, peer.traffic(hs, !server)))
}

struct Pending {
    raw: Vec<u8>,
    label: &'static str,
    retries: Retries,
}
impl Pending {
    fn new(label: &'static str, kind: u8, bytes: Vec<u8>) -> Self {
        let mut raw = vec![kind];
        raw.extend(bytes);
        Self {
            raw,
            label,
            retries: Retries::new(Instant::now(), label == "cancel"),
        }
    }
    fn tick(&mut self, link: &mut Link) -> Result<()> {
        match self.retries.poll(Instant::now()) {
            Attempt::Wait => Ok(()),
            Attempt::Send => link.send(&self.raw, self.label),
            Attempt::Abort => Err(()),
        }
    }
    fn matches(&self, p: &[u8]) -> bool {
        p.first() == Some(&4) && p[1..] == Sha256::digest(&self.raw)[..]
    }
}
#[derive(Default)]
struct Delivered(Option<[u8; 32]>);
fn receipt(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![4];
    out.extend(Sha256::digest(raw));
    out
}
impl Delivered {
    fn accept(
        &mut self,
        link: &mut Link,
        ch: &mut Channel,
        p: &[u8],
        expected: bool,
        plain: Option<&[u8]>,
        label: &str,
    ) -> Result<bool> {
        let digest: [u8; 32] = Sha256::digest(p).into();
        let action = control_action(self.0 == Some(digest), self.0.is_some(), expected);
        if action == 0 {
            return Err(());
        }
        if action == 2 {
            println!("duplicate {label}");
        }
        if action == 1 {
            link.check("dispatch")?;
            let data = ch.open(link.now(), link.current(), &p[1..])?;
            if data.as_ref().map(|v| v.as_slice()) != plain {
                return Err(());
            }
            self.0 = Some(digest);
        }
        link.send(&receipt(p), label)?;
        Ok(action == 1)
    }
}

fn serve(mut link: Link, mut ch: Channel, count: usize) -> Result<()> {
    let mut sender = Sender::new(8, 64).unwrap();
    let mut pending = VecDeque::new();
    let (mut request, mut cancel, mut end) = (
        Delivered::default(),
        Delivered::default(),
        Delivered::default(),
    );
    let mut closing: Option<Pending> = None;
    let mut shutdown = Shutdown::default();
    let mut sent = 0;
    let mut due = Instant::now();
    let mut smallest = 64;
    let mut highest = 0_f64;
    let mut low = f64::INFINITY;
    let mut adjust = due;
    let adaptive = std::env::var("PEERS_CONTROLLER").as_deref() == Ok("adaptive");
    let mut previous = 0.;
    let mut recovering = false;
    let guarded = std::env::var("PEERS_RECOVERY").as_deref() == Ok("guarded");
    let bounded = guarded || std::env::var("PEERS_RECOVERY").as_deref() == Ok("bounded");
    let mut rounds = 0u8;
    let mode = if !adaptive {
        Recovery::Head
    } else if !bounded && std::env::var("PEERS_RECOVERY").as_deref() != Ok("selective") {
        Recovery::Flight
    } else {
        Recovery::Selective
    };
    let mut retries = 0;
    let mut probes = 0;
    let timing = std::env::var("PEERS_AGE")
        .ok()
        .map(|s| s.parse::<u32>().unwrap());
    let mut fast = 0;
    loop {
        for _ in 0..64 {
            let Some(p) = link.poll(to_server)? else {
                break;
            };
            match p[0] {
                3 if p.len() == 34 => {
                    request.accept(&mut link, &mut ch, &p, true, Some(b"stream"), "request_ack")?;
                }
                5 => {
                    cancel.accept(
                        &mut link,
                        &mut ch,
                        &p,
                        request.0.is_some(),
                        Some(b"cancel"),
                        "cancel_ack",
                    )?;
                }
                3 if p.len() == 28 => {
                    let now = Instant::now();
                    if !shutdown.accepts_final(now) {
                        return Err(());
                    }
                    if end.accept(&mut link, &mut ch, &p, true, None, "final_ack")?
                        && !shutdown.confirmed(now)
                    {
                        return Err(());
                    }
                }
                2 if p.len() == 17 => {
                    let old = sender.base();
                    let window = sender.window();
                    sender.ack(
                        u64::from_be_bytes(p[1..9].try_into().unwrap()),
                        u64::from_be_bytes(p[9..].try_into().unwrap()),
                    );
                    let rtt = sender.rtt();
                    if adaptive {
                        // Discard the legacy per-ACK increase. A stale ACK
                        // never earns a probe, even when the timer expired.
                        sender.set_window(window);
                        if old < sender.base() && rtt > 0. {
                            low = low.min(rtt);
                            let now = Instant::now();
                            if now >= adjust {
                                let high = rtt > low * 1.30;
                                let rising = previous > 0. && rtt > previous * 1.20;
                                let proposed = adapt(window, high, rising, recovering);
                                let growth = if guarded {
                                    ruix_transport::policy::guarded_growth
                                } else {
                                    ruix_transport::policy::limit_growth
                                };
                                sender.set_window(growth(window, proposed, rounds));
                                rounds = rounds.saturating_sub(1);
                                probes += usize::from(high && sender.window() > window);
                                smallest = smallest.min(sender.window());
                                highest = highest.max(rtt);
                                recovering = false;
                                previous = rtt;
                                adjust = now + Duration::from_secs_f64(rtt);
                            }
                        }
                    } else if old < sender.base() && rtt > 0. {
                        low = low.min(rtt);
                        if rtt > low * 1.3 {
                            sender.set_window(window);
                            if Instant::now() >= adjust {
                                sender.set_window(if link.fault == "probe" {
                                    congested(window).max(window.min(16))
                                } else {
                                    congested(window)
                                });
                                smallest = smallest.min(sender.window());
                                highest = highest.max(rtt);
                                adjust = Instant::now() + Duration::from_secs_f64(rtt);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let drained = request.0.is_some()
            && (sent == count || cancel.0.is_some())
            && pending.is_empty()
            && sender.is_empty();
        match shutdown.poll(Instant::now(), drained) {
            Action::Close => {
                closing = Some(Pending::new(
                    "close",
                    3,
                    ch.seal(link.now(), link.current(), None)?,
                ))
            }
            Action::Retry => closing.as_mut().ok_or(())?.tick(&mut link)?,
            Action::Linger => link.check("linger")?,
            Action::Retire => {
                assert!(ch.keys.is_none());
                if let Some(percent) = timing {
                    println!("timing {percent} {fast} {}", retries - fast);
                }
                println!(
                    "pressure {smallest} {:.1} {probes} {retries}",
                    highest * 1000.
                );
                println!("served {sent}");
                return Ok(());
            }
            Action::Stream if request.0.is_some() => {
                if (mode != Recovery::Selective || Instant::now() >= due)
                    && let Some(p) = sender
                        .retry_after(
                            mode,
                            Duration::from_secs_f64(
                                sender.rtt() * f64::from(timing.unwrap_or(0)) / 100.,
                            ),
                        )
                        .map_err(|_| ())?
                {
                    retries += 1;
                    fast += usize::from(p.fast);
                    if bounded {
                        rounds = 16;
                    }
                    recovering = true;
                    link.send(p.bytes, "retry")?;
                    if mode == Recovery::Selective {
                        due = Instant::now()
                            + Duration::from_micros(pace(
                                sender.window(),
                                (sender.rtt() * 1e6).clamp(1000., 3200000.) as u64,
                            ));
                    }
                }
                if pending.is_empty() && sent < count && cancel.0.is_none() {
                    link.check("seal")?;
                    let record = ch.seal(link.now(), link.current(), Some(&[sent as u8; 16384]))?;
                    pending.extend(record.chunks(1093).map(Vec::from));
                    sent += 1;
                }
                if Instant::now() >= due
                    && sender.can_send()
                    && let Some(chunk) = pending.pop_front()
                {
                    let bytes = frame(1, sender.next(), &chunk);
                    let bytes = sender.enqueue(bytes).map_err(|_| ())?;
                    link.send(bytes, "data")?;
                    let us = if sender.rtt() == 0. {
                        20000
                    } else {
                        (sender.rtt() * 1e6).min(3200000.) as u64
                    };
                    due = (due + Duration::from_micros(pace(sender.window(), us)))
                        .max(Instant::now());
                }
            }
            Action::Stream if link.now() <= 5000 => {}
            _ => return Err(()),
        }
        std::thread::sleep(Duration::from_micros(65));
    }
}
fn consume(mut link: Link, mut ch: Channel, count: usize, cancelling: bool) -> Result<()> {
    let mut control = Some(Pending::new(
        "request",
        3,
        ch.seal(link.now(), link.current(), Some(b"stream"))?,
    ));
    let mut delayed = if link.fault == "delayed" {
        Some(control.as_ref().unwrap().raw.clone())
    } else {
        None
    };
    let mut receiver = Receiver::default();
    let mut end = Delivered::default();
    let mut record = Vec::with_capacity(MAX);
    let mut got = 0;
    let mut gap = 0;
    let begin = Instant::now();
    let mut last = begin;
    let mut cancel_sent = false;
    loop {
        if let Some(c) = control.as_mut() {
            c.tick(&mut link)?;
        }
        for _ in 0..64 {
            let Some(p) = link.poll(to_client)? else {
                break;
            };
            match p[0] {
                4 if control.as_ref().is_some_and(|c| c.matches(&p)) => {
                    control = None;
                    if end.0.is_some() {
                        assert!(ch.keys.is_none());
                        if cancelling {
                            assert!(cancel_sent && (8..count).contains(&got));
                        } else {
                            assert_eq!(got, count);
                        }
                        println!(
                            "received {got} {:.3} {gap}",
                            last.duration_since(begin).as_secs_f64()
                        );
                        return Ok(());
                    }
                }
                1 if p.len() >= 10 && end.0.is_none() => {
                    let n = u64::from_be_bytes(p[1..9].try_into().unwrap());
                    let mask = receiver.try_data(n, &p[9..], |chunk| {
                        if record.len() + chunk.len() > MAX || got >= count {
                            return Err(());
                        }
                        record.extend(chunk);
                        if record.len() == MAX {
                            let data = ch.open(link.now(), link.current(), &record)?.ok_or(())?;
                            if data.as_slice() != [got as u8; 16384] {
                                return Err(());
                            }
                            got += 1;
                            record.clear();
                            gap = gap.max(last.elapsed().as_millis());
                            last = Instant::now();
                            if got % 64 == 0 || matches!(link.fault.as_str(), "tcp" | "probe") {
                                println!("progress {got} {:.3}", begin.elapsed().as_secs_f64());
                            }
                        }
                        Ok(())
                    })?;
                    if receiver.base() > 0 && control.as_ref().is_some_and(|c| c.label == "request")
                    {
                        control = None;
                    }
                    link.send(&frame(2, receiver.base(), &mask.to_be_bytes()), "ack")?;
                    if got >= 8
                        && let Some(raw) = delayed.take()
                    {
                        link.send(&raw, "duplicate")?;
                    }
                    if cancelling && got >= 8 && !cancel_sent {
                        control = Some(Pending::new(
                            "cancel",
                            5,
                            ch.seal(link.now(), link.current(), Some(b"cancel"))?,
                        ));
                        cancel_sent = true;
                    }
                }
                3 if p.len() == 28 => {
                    let fresh = end.accept(
                        &mut link,
                        &mut ch,
                        &p,
                        record.is_empty()
                            && (got == count || (cancel_sent && got >= 8 && got < count)),
                        None,
                        "close_ack",
                    )?;
                    if fresh {
                        control = Some(Pending::new(
                            "final",
                            3,
                            ch.seal(link.now(), link.current(), None)?,
                        ));
                    }
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_micros(65));
    }
}

#[test]
fn duplicate_control_never_reopens() {
    for expected in [true, false] {
        assert_eq!(control_action(true, true, expected), 2);
        assert_eq!(control_action(false, true, expected), 0);
    }
    let c = Pending::new("test", 3, vec![1, 2]);
    let mut receipt = vec![4];
    receipt.extend(Sha256::digest(&c.raw));
    assert!(c.matches(&receipt));
    receipt[1] ^= 1;
    assert!(!c.matches(&receipt));
}

#[test]
#[ignore = "run peers.py in a fresh loopback namespace"]
fn independent_peer() {
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .count(),
        1
    );
    let server = std::env::var("ROLE").unwrap() == "server";
    let case = std::env::var("SCENARIO").unwrap();
    let count = if case == "tcp" && std::env::var_os("PEERS_LONG").is_some() {
        1536
    } else if matches!(case.as_str(), "steady" | "changing" | "tcp" | "probe") {
        512
    } else {
        64
    };
    let mut secret = Zeroizing::new([0; 32]);
    std::io::stdin().read_exact(&mut *secret).unwrap();
    let ports = [41401, 41402];
    let udp = UdpSocket::bind(("127.0.0.1", ports[server as usize])).unwrap();
    udp.connect(("127.0.0.1", ports[!server as usize])).unwrap();
    udp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    if server {
        println!("bound");
    }
    let result = setup(udp, secret, server, case.clone()).and_then(|(link, ch)| {
        if server {
            serve(link, ch, count)
        } else {
            consume(link, ch, count, case.starts_with("cancel"))
        }
    });
    if case.starts_with("revoke-") {
        if server {
            assert!(result.is_err());
            println!("retired");
        }
        return;
    }
    result.unwrap();
}

#[test]
fn draft_one_datagram_trace() {
    // Public coins. Session 9 is distinct from the record-only vector.
    let mut packets = include_str!("../../../../wire1.txt").lines();
    let secret = Zeroizing::new([1; 32]);
    let id = [9; 32];
    let mut directions = [
        session::lane(&secret, id, false),
        session::lane(&secret, id, true),
    ];
    let mut verify = |server: bool, packet: &[u8]| {
        let (label, hex) = packets.next().unwrap().split_once(' ').unwrap();
        let n = u64::from_be_bytes(packet[58..66].try_into().unwrap());
        assert_eq!(label, format!("{}_{n}", if server { "s" } else { "c" }));
        assert_eq!(hex.len(), packet.len() * 2);
        for (i, b) in packet.iter().enumerate() {
            assert_eq!(
                *b,
                u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap(),
                "{label} byte {i}"
            );
        }
    };
    let mut draws = 0;
    let (mut client, mut server) = profile(
        Fault::None,
        |buf| {
            draws += 1;
            buf.fill(draws);
            Ok(())
        },
        &mut Run {
            observer: &mut |name, bytes| match name {
                "packet1" | "packet2" => verify(false, bytes),
                "M2" | "M3" | "M4" => {
                    let from_server = name != "M3";
                    for chunk in bytes.chunks(1102) {
                        verify(
                            from_server,
                            &directions[usize::from(from_server)].seal(chunk).unwrap(),
                        );
                    }
                }
                _ => {}
            },
            route: None,
        },
        Some(RandomOpening {
            id,
            commit: &mut |n| n == id,
        }),
    )
    .unwrap();
    let mut send = |from_server: bool, raw: &[u8]| {
        assert!(if from_server {
            to_client(raw)
        } else {
            to_server(raw)
        });
        verify(
            from_server,
            &directions[usize::from(from_server)].seal(raw).unwrap(),
        );
    };
    let request = Pending::new("request", 3, client.seal(5, true, Some(b"stream")).unwrap());
    send(false, &request.raw);
    send(true, &receipt(&request.raw));
    assert_eq!(
        server
            .open(5, true, &request.raw[1..])
            .unwrap()
            .unwrap()
            .as_slice(),
        b"stream"
    );
    let mut rx = Receiver::default();
    let mut record = Vec::new();
    for (i, chunk) in server
        .seal(6, true, Some(&[0; 16384]))
        .unwrap()
        .chunks(1093)
        .enumerate()
    {
        send(true, &frame(1, i as u64, chunk));
        let mask = rx.data(i as u64, chunk, |p| record.extend_from_slice(p));
        send(false, &frame(2, rx.base(), &mask.to_be_bytes()));
    }
    assert_eq!(
        client.open(6, true, &record).unwrap().unwrap().as_slice(),
        [0; 16384]
    );
    let cancel = Pending::new("cancel", 5, client.seal(7, true, Some(b"cancel")).unwrap());
    send(false, &cancel.raw);
    send(true, &receipt(&cancel.raw));
    assert_eq!(
        server
            .open(7, true, &cancel.raw[1..])
            .unwrap()
            .unwrap()
            .as_slice(),
        b"cancel"
    );
    let close = Pending::new("close", 3, server.seal(8, true, None).unwrap());
    send(true, &close.raw);
    send(false, &receipt(&close.raw));
    assert!(client.open(8, true, &close.raw[1..]).unwrap().is_none());
    let end = Pending::new("final", 3, client.seal(9, true, None).unwrap());
    assert!(server.open(9, true, &end.raw[1..]).unwrap().is_none());
    for _ in 0..2 {
        send(false, &end.raw);
        send(true, &receipt(&end.raw));
    }
    assert!(client.keys.is_none() && server.keys.is_none());
    assert!(packets.next().is_none());
}

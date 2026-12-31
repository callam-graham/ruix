// One fixed flow per isolated process. No TUN device, routing or public socket.
use super::*;
const LIMIT: usize = 1200;
const COST: usize = 74;
const RECORD: usize = 16411;
include!("../../../../delivery/src/host.rs");
include!("../../../../delivery/src/flow.rs");

struct Pair<'a> {
    udp: [UdpSocket; 2],
    hosts: [Option<Host>; 2],
    lanes: Option<[Direction; 2]>,
    store: &'a Counter,
    session: u64,
    start: Instant,
    budget: Budget,
    case: String,
    dropped: bool,
    large_downstream: usize,
    packets: [usize; 2],
    rejected: usize,
    // One previously emitted M1 TCP segment, replayed below the stream
    // in a fresh authenticated envelope. Never regenerate a flight.
    probe: Option<Vec<u8>>,
    retries: usize,
}
fn host(i: usize) -> Result<Host> {
    let mut seed = [0; 8];
    getrandom::fill(&mut seed).map_err(|_| ())?;
    Ok(Host::configured(
        i,
        CongestionControl::Reno,
        u64::from_ne_bytes(seed),
    ))
}
impl Pair<'_> {
    fn tcp(&mut self, i: usize) -> &mut Socket<'static> {
        self.hosts[i].as_mut().unwrap().tcp()
    }
    fn now(&self) -> u64 {
        5 + self.start.elapsed().as_millis() as u64
    }
    fn tick(&mut self) -> Result<()> {
        if self.start.elapsed().as_secs() >= if self.budget.confirmed { 90 } else { 10 } {
            return Err(());
        }
        if !self.budget.confirmed
            && self.case != "reply"
            && self.retries < 2
            && self.start.elapsed().as_millis() >= 750 * (self.retries as u128 + 1)
            && let Some(raw) = self.probe.as_ref()
        {
            let packet = self.lanes.as_mut().ok_or(())?[0].seal(raw)?;
            self.udp[0].send(&packet).map_err(|_| ())?;
            self.packets[0] += 1;
            self.retries += 1;
        }
        let now = Time::from_micros(self.start.elapsed().as_micros() as i64);
        let lanes = self.lanes.as_mut().ok_or(())?;
        for i in 0..2 {
            let mut buf = [0; 1201];
            for _ in 0..64 {
                let n = match self.udp[i].recv(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    _ => return Err(()),
                };
                if n > 1000 && i == 0 && self.budget.confirmed {
                    self.large_downstream += 1;
                }
                if !self.dropped
                    && n > 1000
                    && ((self.case == "loss" && i == 0 && self.budget.confirmed)
                        || (self.case == "middle" && i == 0 && self.large_downstream == 400)
                        || (matches!(self.case.as_str(), "reply" | "retry")
                            && i == 0
                            && !self.budget.confirmed)
                        || (self.case == "flight" && i == 1 && !self.budget.confirmed))
                {
                    self.dropped = true;
                    continue;
                }
                let Some(raw) =
                    authenticate(&mut lanes[1 - i], &buf[..n], |raw| allowed(raw, i == 0))
                else {
                    self.rejected += 1;
                    continue;
                };
                if i == 1 {
                    if self.hosts[1].is_none() {
                        if raw[33] != 2 || raw.len() != 20 + usize::from(raw[32] >> 4) * 4 {
                            continue;
                        }
                        self.store.commit(self.session).map_err(|_| ())?;
                        self.hosts[1] = Some(host(1)?);
                    }
                    self.budget.credit =
                        credit(self.budget.credit, n as u64, false, self.budget.confirmed)
                            .ok_or(())?;
                }
                let h = self.hosts[i].as_mut().ok_or(())?;
                h.wire.input = Some(raw.to_vec());
                h.poll(now);
            }
            if let Some(h) = self.hosts[i].as_mut() {
                h.poll(now);
                // Keep unsent segments until authenticated ACKs supply credit.
                // The wire burst limit also counts these pending packets.
                let mut issued = 0;
                for raw in &h.wire.output {
                    if i == 1
                        && !self.budget.confirmed
                        && self.budget.credit < (raw.len() + COST) as u64
                    {
                        break;
                    }
                    if i == 0
                        && !self.budget.confirmed
                        && raw.len() == CHUNK
                        && self.probe.is_none()
                    {
                        self.probe = Some(raw.clone());
                    }
                    let mut packet = lanes[i].seal(raw)?;
                    if i == 1 {
                        self.budget.spend(packet.len())?;
                    }
                    if self.case == "invalid" && i == 0 {
                        packet[42] ^= 1;
                    }
                    self.udp[i].send(&packet).map_err(|_| ())?;
                    self.packets[i] += 1;
                    issued += 1;
                }
                h.wire.output.drain(..issued);
                if h.wire.output.len() > 8 {
                    return Err(());
                }
            }
        }
        std::thread::sleep(Duration::from_micros(250));
        Ok(())
    }
    fn connect(&mut self, secret: &Secret, flight: &[u8]) -> Result<Vec<u8>> {
        self.lanes = Some([false, true].map(|server| Direction::new(secret, self.session, server)));
        while !self.tcp(0).may_send() || self.hosts[1].as_mut().is_none_or(|h| !h.tcp().may_send())
        {
            self.tick()?;
            if self.case == "invalid" && self.rejected > 0 {
                return Err(());
            }
        }
        self.deliver(false, flight.to_vec())
    }
}
impl Route for Pair<'_> {
    fn session(&self) -> u64 {
        self.session
    }
    fn stream_open(&mut self, secret: &Secret, flight: &[u8]) -> Option<Result<Vec<u8>>> {
        Some(self.connect(secret, flight))
    }
    fn opening(&mut self, _: &Secret, _: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]> {
        Err(())
    }
    fn commit(&mut self) -> Result<()> {
        Err(())
    }
    fn deliver(&mut self, server: bool, data: Vec<u8>) -> Result<Vec<u8>> {
        let i = usize::from(server);
        let mut out = vec![0; data.len()];
        let (mut sent, mut got) = (0, 0);
        while got < out.len() {
            if sent < data.len() {
                sent += self.tcp(i).send_slice(&data[sent..]).map_err(|_| ())?;
            }
            self.tick()?;
            if self.tcp(1 - i).can_recv() {
                got += self
                    .tcp(1 - i)
                    .recv_slice(&mut out[got..])
                    .map_err(|_| ())?;
            }
        }
        Ok(out)
    }
}

#[test]
#[ignore = "use integrated.py"]
fn integrated_stream() {
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .count(),
        1
    );
    let case = std::env::var("STREAM_CASE").unwrap();
    let root = Scratch::new();
    let provision = |role: &str| {
        let d = root.0.join(role);
        let w = root.0.join(format!("{role}-authority"));
        Counter::provision(&d, &w).unwrap();
        Counter::open(&d, &w).unwrap()
    };
    let client = provision("client");
    let store = provision("server");
    let udp = [0, 1].map(|_| UdpSocket::bind("127.0.0.1:0").unwrap());
    for i in 0..2 {
        udp[i].connect(udp[1 - i].local_addr().unwrap()).unwrap();
        udp[i].set_nonblocking(true).unwrap();
    }
    let mut pair = Pair {
        udp,
        hosts: [Some(host(0).unwrap()), None],
        lanes: None,
        store: &store,
        session: client.reserve().unwrap(),
        start: Instant::now(),
        budget: Budget::default(),
        case: case.clone(),
        dropped: false,
        large_downstream: 0,
        packets: [0; 2],
        rejected: 0,
        probe: None,
        retries: 0,
    };
    if case == "stale" {
        store.commit(pair.session).unwrap();
    }
    let outcome = execute(
        Fault::None,
        |b| getrandom::fill(b).map_err(|_| ()),
        &mut Run {
            observer: &mut |_, _| {},
            route: Some(&mut pair),
        },
    );
    if matches!(case.as_str(), "invalid" | "stale") {
        assert!(outcome.is_err() && pair.hosts[1].is_none() && pair.packets[1] == 0);
        assert_eq!(store.floor().unwrap(), u64::from(case == "stale"));
        println!("stream {case} silent");
        return;
    }
    if case == "reply" && outcome.is_err() {
        assert!(pair.dropped && !pair.budget.confirmed && pair.start.elapsed().as_secs() >= 10);
        assert_eq!(store.floor().unwrap(), pair.session);
        println!("stream reply deadline");
        return;
    }
    let (mut a, mut b) = outcome.unwrap();
    let handshake = pair.start.elapsed().as_millis();
    pair.probe = None;
    if case == "retry" {
        assert!(pair.retries > 0);
    }
    pair.budget.confirmed = true;
    let request = pair
        .deliver(false, a.seal(pair.now(), true, Some(b"stream")).unwrap())
        .unwrap();
    assert_eq!(
        b.open(pair.now(), true, &request)
            .unwrap()
            .unwrap()
            .as_slice(),
        b"stream"
    );
    let start = Instant::now();
    let mut last = start;
    let (mut sent, mut got, mut used, mut gap, mut stalls) = (0, 0, 0, 0, 0);
    let mut buf = [0; RECORD];
    let count = if std::env::var_os("TRACE_RECOVERY").is_some() {
        64
    } else if matches!(case.as_str(), "flight" | "retry") {
        8
    } else {
        512
    };
    while got < count {
        while sent < count && sent - got < 8 {
            let socket = pair.tcp(1);
            if socket.send_capacity() - socket.send_queue() < RECORD {
                break;
            }
            let frame = b
                .seal(pair.now(), true, Some(&[sent as u8; 16384]))
                .unwrap();
            assert_eq!(pair.tcp(1).send_slice(&frame).unwrap(), RECORD);
            sent += 1;
        }
        pair.tick().unwrap();
        while pair.tcp(0).can_recv() {
            used += pair.tcp(0).recv_slice(&mut buf[used..]).unwrap();
            if used == RECORD {
                assert_eq!(
                    a.open(pair.now(), true, &buf).unwrap().unwrap().as_slice(),
                    [got as u8; 16384]
                );
                let delta = last.elapsed().as_millis();
                gap = gap.max(delta);
                stalls += usize::from(delta >= 250);
                last = Instant::now();
                got += 1;
                used = 0;
            }
        }
    }
    let rate = got as f64 / 64. / start.elapsed().as_secs_f64();
    for server in [true, false] {
        let (tx, rx) = if server {
            (&mut b, &mut a)
        } else {
            (&mut a, &mut b)
        };
        let end = pair
            .deliver(server, tx.seal(pair.now(), true, None).unwrap())
            .unwrap();
        assert!(rx.open(pair.now(), true, &end).unwrap().is_none());
    }
    assert_eq!(
        pair.dropped,
        matches!(
            case.as_str(),
            "loss" | "middle" | "flight" | "reply" | "retry"
        )
    );
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak = status
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    println!(
        "stream {case} {handshake} {got} {rate:.3} {gap} {stalls} {} {peak}",
        pair.packets.iter().sum::<usize>()
    );
}

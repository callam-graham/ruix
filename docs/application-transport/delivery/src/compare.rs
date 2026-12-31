// Both endpoints run on one thread. Only connected loopback sockets are used.
use delivery_control::*;
use kcp::Kcp;
use std::{
    cell::RefCell,
    io::{self, Write},
    net::UdpSocket,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
#[derive(Clone, Default)]
struct Out(Rc<RefCell<Vec<Vec<u8>>>>);
impl Write for Out {
    fn write(&mut self, p: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().push(p.to_vec());
        Ok(p.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct Side {
    sock: UdpSocket,
    k: Option<Kcp<Out>>,
    out: Out,
    rx: Receiver,
    seq: u64,
    paced: bool,
    immediate: bool,
    pending: std::collections::VecDeque<Vec<u8>>,
    next: Instant,
}
impl Side {
    fn k(&mut self) -> &mut Kcp<Out> {
        self.k.get_or_insert_with(|| {
            let mut k = Kcp::new(1, self.out.clone());
            k.set_mtu(LIMIT - OVERHEAD).unwrap();
            k.set_interval(10);
            if self.paced {
                k.set_wndsize(128, 128);
                k.set_nodelay(true, 10, 2, false);
            }
            k
        })
    }
}
struct Link {
    p: [Side; 2],
    dir: PathBuf,
    start: Instant,
    loss: bool,
    dropped: bool,
    packets: u64,
    bytes: u64,
    state: u8,
}
impl Link {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("delivery-compare-{}", std::process::id()));
        Grant::provision(&dir).unwrap();
        let sender = dir.join("sender");
        Grant::provision(&sender).unwrap();
        let start = Instant::now();
        let session = Grant::reserve(&sender).unwrap();
        assert_eq!(session, 1);
        let p = [
            Receiver::client(1, 1),
            Receiver::new(Grant::load(&dir).unwrap()),
        ]
        .map(|rx| Side {
            sock: UdpSocket::bind("127.0.0.1:0").unwrap(),
            k: None,
            out: Out::default(),
            rx,
            seq: 0,
            paced: std::env::var("CARRIER").as_deref() == Ok("paced"),
            immediate: std::env::var("CARRIER").as_deref() == Ok("immediate"),
            pending: Default::default(),
            next: start,
        });
        for i in 0..2 {
            p[i].sock
                .connect(p[1 - i].sock.local_addr().unwrap())
                .unwrap();
            p[i].sock.set_nonblocking(true).unwrap();
        }
        Self {
            p,
            dir,
            start,
            loss: std::env::args().any(|a| a == "loss"),
            dropped: false,
            packets: 0,
            bytes: 0,
            state: 0,
        }
    }
    fn tick(&mut self, from: usize) {
        if self.state == 3 {
            return;
        }
        let mut buf = [0; LIMIT + 1];
        let ms = self.start.elapsed().as_millis();
        assert!(ms < 90000, "deadline");
        for i in 0..2 {
            let p = &mut self.p[i];
            while let Ok(n) = p.sock.recv(&mut buf) {
                if self.loss && !self.dropped && i == 0 && from == 1 && n > OVERHEAD + 24 {
                    self.dropped = true;
                    continue;
                }
                let Some(bytes) =
                    p.rx.check((i == 1).then_some(&self.dir), 10 + (1 - i) as u8, &buf[..n])
                        .unwrap()
                else {
                    continue;
                };
                if i == 1 {
                    self.state = transition(self.state, true, false, false);
                }
                p.k().input(bytes).unwrap();
                if p.immediate {
                    p.k().update(ms as u32).unwrap();
                    p.k().flush().unwrap();
                }
            }
            if let Some(k) = &mut p.k {
                k.update(ms as u32).unwrap();
            }
            p.pending.extend(p.out.0.take());
            assert!(p.pending.len() <= 256);
            let now = Instant::now();
            // Allow up to 2 ms of pacing credit after an idle period.
            p.next = p.next.max(now - Duration::from_millis(2));
            while !p.pending.is_empty() && (!p.paced || p.next <= now) {
                let raw = p.pending.pop_front().unwrap();
                if p.paced {
                    p.next += Duration::from_nanos((raw.len() + OVERHEAD) as u64 * 500);
                }
                p.seq += 1;
                let packet = wrap(10 + i as u8, 1, 1, p.seq, &raw);

                assert_eq!(p.sock.send(&packet).unwrap(), packet.len());
                self.packets += 1;
                self.bytes += packet.len() as u64;
            }
        }
    }
}
trait Transfer {
    fn transfer(&mut self, from: usize, data: &[u8]) -> Vec<u8>;
}
impl Transfer for Link {
    fn transfer(&mut self, from: usize, data: &[u8]) -> Vec<u8> {
        let to = 1 - from;
        assert_eq!(self.p[from].k().send(data).unwrap(), data.len());

        let mut dst = vec![0; data.len()];
        loop {
            self.tick(from);
            if let Some(k) = &mut self.p[to].k
                && let Ok(n) = k.recv(&mut dst)
            {
                assert_eq!(&dst[..n], data);
                return dst;
            }
            std::thread::sleep(Duration::from_micros(250));
        }
    }
}
#[cfg(all(feature = "smoltcp", feature = "tls"))]
mod hybrid;
#[cfg(all(feature = "noise", not(feature = "tls")))]
mod noise;
#[cfg(feature = "tls")]
mod tls;

#[cfg(feature = "smoltcp")]
mod embedded;
#[cfg(all(feature = "noise", not(feature = "tls")))]
mod tcp;
struct Playback {
    last: Instant,
    gap: Duration,
    deadline: Instant,
    stalls: usize,
}
impl Playback {
    fn new(start: Instant) -> Self {
        Self {
            last: start,
            gap: Duration::ZERO,
            deadline: start + Duration::from_millis(500),
            stalls: 0,
        }
    }
    fn record(&mut self) {
        let now = Instant::now();
        self.gap = self.gap.max(now - self.last);
        self.last = now;
        // One 16 KiB record every 32 ms at 4.096 Mbit/s.
        if now > self.deadline {
            self.stalls += 1;
            self.deadline = now;
        }
        self.deadline += Duration::from_millis(32);
    }
}
impl std::fmt::Display for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.gap.as_millis(), self.stalls)
    }
}
fn main() {
    #[cfg(all(feature = "smoltcp", feature = "tls"))]
    if std::env::args().any(|a| a == "draft-stream") {
        return draft_stream();
    }
    let records = if std::env::args().any(|a| a == "long") {
        256
    } else {
        32
    };
    #[cfg(all(feature = "noise", not(feature = "tls")))]
    if std::env::var("CARRIER").as_deref() == Ok("tcp") {
        let depth = std::env::var("PIPELINE").unwrap().parse().unwrap();
        assert!((1..=8).contains(&depth));
        return tcp::run(depth, records);
    }
    #[cfg(feature = "smoltcp")]
    if let Ok(mode) = std::env::var("CARRIER")
        && matches!(mode.as_str(), "reno" | "cubic" | "paced-reno" | "adaptive")
    {
        return embedded::run(records, mode == "cubic");
    }
    let mut link = Link::new();
    #[cfg(feature = "tls")]
    let mut session = tls::Session::new(&mut link);
    #[cfg(all(feature = "noise", not(feature = "tls")))]
    let mut session = noise::Session::new(&mut link);
    // Require a protected client message before counting confirmation.
    session.send(&mut link, 0, b"confirm");
    link.state = transition(link.state, false, true, false);
    assert_eq!(link.state, 2);
    if let Some(depth) = std::env::var_os("PIPELINE") {
        let depth: usize = depth.to_str().unwrap().parse().unwrap();
        assert!((1..=8).contains(&depth));
        let revoke = std::env::args().any(|x| x == "revoke");

        let mut sent = 0;
        let mut received = 0;
        let mut peak = 0;
        let mut packet = [0u8; 17000];
        let start = Instant::now();
        let mut stats = Playback::new(start);
        while received < records {
            while sent < records && sent - received < depth {
                let k = link.p[1].k.as_mut().unwrap();
                let segments = 16406usize.div_ceil(k.mss());
                if !enqueue(link.state, k.wait_snd(), segments) {
                    break;
                }
                let encoded = session.encode(&[sent as u8; 16384]);
                assert!(encoded.len() <= 16406);
                assert_eq!(k.send(&encoded).unwrap(), encoded.len());
                peak = peak.max(k.wait_snd());
                assert!(peak <= 128);
                sent += 1;
            }
            link.tick(1);
            while let Ok(n) = link.p[0].k().recv(&mut packet) {
                session.verify(&packet[..n], &[received as u8; 16384]);
                stats.record();
                received += 1;
            }
            if revoke && received > 0 {
                assert!(sent > received && link.p[1].k().wait_snd() > 0);
                link.state = transition(link.state, false, false, true);
                link.p[1].rx.revoke(&link.dir).unwrap();
                for p in &mut link.p {
                    p.k = None;
                    p.pending.clear();
                    p.out.0.borrow_mut().clear();
                }
                let count = link.packets;
                for _ in 0..30 {
                    link.tick(1);
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert_eq!(link.packets, count);
                assert!(!enqueue(link.state, 0, 1) && !Grant::load(&link.dir).unwrap().active);
                break;
            }
            std::thread::sleep(Duration::from_micros(250));
        }
        println!(
            "{} {:.3} {} {}{}",
            received,
            received as f64 / 64. / start.elapsed().as_secs_f64(),
            peak,
            link.packets,
            if std::env::var_os("CARRIER").is_some() {
                format!(" {stats}")
            } else {
                String::new()
            }
        );
        std::fs::remove_dir_all(link.dir).unwrap();
        return;
    }
    let confirm = link.start.elapsed().as_secs_f64();
    let then = Instant::now();
    for i in 0..64 {
        session.send(&mut link, 1, &[i; 16384]);
    }
    let seconds = then.elapsed().as_secs_f64();
    assert_eq!(link.loss, link.dropped);
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let rss = status
        .lines()
        .find(|s| s.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    println!(
        "{:.2} {:.3} {} {} {}",
        confirm * 1000.,
        1. / seconds,
        link.packets,
        link.bytes,
        rss
    );
    std::fs::remove_dir_all(link.dir).unwrap();
}

// Pipe only public lab ciphertext between the isolated research workspaces.
// Each batch contains eight complete sealed records and is echoed only
// from the receiving carrier. The caller authenticates every returned byte.
#[cfg(all(feature = "tls", feature = "smoltcp"))]
fn draft_stream() {
    use std::io::Read;
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .count(),
        1
    );
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut first = [0; 28];
    input.read_exact(&mut first).unwrap();
    if std::env::var("CARRIER").as_deref() == Ok("adaptive") {
        return embedded::draft_stream(&first, input, output);
    }
    let mut link = Link::new();
    output.write_all(&link.transfer(0, &first)).unwrap();
    output.flush().unwrap();
    link.state = transition(link.state, false, true, false);
    assert_eq!(link.state, 2);
    for _ in 0..8 {
        let mut data = [0; 16411];
        for _ in 0..8 {
            input.read_exact(&mut data).unwrap();
            loop {
                let k = link.p[1].k();
                if enqueue(link.state, k.wait_snd(), data.len().div_ceil(k.mss())) {
                    break;
                }
                link.tick(1);
                std::thread::sleep(Duration::from_micros(250));
            }
            assert_eq!(link.p[1].k().send(&data).unwrap(), data.len());
        }
        for _ in 0..8 {
            loop {
                link.tick(1);
                if let Ok(n) = link.p[0].k().recv(&mut data) {
                    assert_eq!(n, data.len());
                    output.write_all(&data).unwrap();
                    break;
                }
                std::thread::sleep(Duration::from_micros(250));
            }
        }
        output.flush().unwrap();
    }
    for from in [1, 0] {
        let mut end = [0; 27];
        input.read_exact(&mut end).unwrap();
        output.write_all(&link.transfer(from, &end)).unwrap();
        output.flush().unwrap();
    }
    assert_eq!(link.loss, link.dropped);
    std::fs::remove_dir_all(link.dir).unwrap();
}

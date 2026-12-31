// Synthetic two-host IP link. No kernel routes or TCP listeners.
use super::*;
#[cfg(feature = "tls")]
const COST: usize = hybrid::COST;
#[cfg(not(feature = "tls"))]
const COST: usize = OVERHEAD;
#[cfg(feature = "tls")]
const RECORD: usize = 16406;
#[cfg(not(feature = "tls"))]
const RECORD: usize = 16400;
include!("host.rs");
impl Host {
    fn new(i: usize, cubic: bool) -> Self {
        Self::configured(
            i,
            if cubic {
                CongestionControl::Cubic
            } else {
                CongestionControl::Reno
            },
            0,
        )
    }
}
// Observe locally generated IPv4/TCP data only. Runs are much shorter than
// half the sequence space, so signed wrapping differences are unambiguous.
#[derive(Default)]
struct Trace {
    end: Option<u32>,
    repeated: usize,
    segments: usize,
    small: usize,
    sent: usize,
    first_repeat: Option<Duration>,
}
impl Trace {
    fn observe(&mut self, packet: &[u8], elapsed: Duration) {
        let tcp = &packet[(packet[0] & 15) as usize * 4..];
        let seq = u32::from_be_bytes(tcp[4..8].try_into().unwrap());
        let len = tcp.len() - (tcp[12] >> 4) as usize * 4;
        if len == 0 {
            return;
        }
        self.segments += 1;
        self.small += usize::from(len < 512);
        let high = self.end.unwrap_or(seq);
        let overlap = high.wrapping_sub(seq) as i32;
        assert!(overlap >= 0);
        let repeated = len.min(overlap as usize);
        if repeated > 0 {
            self.first_repeat.get_or_insert(elapsed);
        }
        self.repeated += repeated;
        self.sent += len;
        self.end = Some(high.wrapping_add((len - repeated) as u32));
    }
}
struct Pair {
    #[cfg(feature = "tls")]
    lanes: [hybrid::Lane; 2],
    trace: Trace,
    link: Link,
    hosts: [Option<Host>; 2],
    cubic: bool,
}
impl Pair {
    fn socket(&mut self, i: usize) -> &mut Socket<'static> {
        self.hosts[i].as_mut().unwrap().tcp()
    }
    fn tick(&mut self) {
        let elapsed = self.link.start.elapsed();
        assert!(elapsed.as_secs() < 90);
        let now = Time::from_micros(elapsed.as_micros() as i64);
        for i in 0..2 {
            let side = &mut self.link.p[i];
            let mut buf = [0; LIMIT + 1];
            // Yield to timers and the other peer even under continuous input.
            for _ in 0..64 {
                let n = match side.sock.recv(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => panic!("{e}"),
                };
                // Drop the first full-size downstream data packet after confirmation.
                if i == 0
                    && self.link.state == 2
                    && self.link.loss
                    && !self.link.dropped
                    && n > 1000
                {
                    self.link.dropped = true;
                    continue;
                }
                #[cfg(feature = "tls")]
                let Some(bytes) = self.lanes[1 - i].open(&buf[..n]) else {
                    continue;
                };
                #[cfg(not(feature = "tls"))]
                let Some(bytes) = side
                    .rx
                    .check((i == 1).then_some(&self.link.dir), 11 - i as u8, &buf[..n])
                    .unwrap()
                else {
                    continue;
                };
                if i == 1 {
                    #[cfg(feature = "tls")]
                    if self.link.state == 0 {
                        assert_eq!(Grant::reserve(&self.link.dir).unwrap(), 1);
                    }
                    self.link.state = transition(self.link.state, true, false, false);
                }
                let h = self.hosts[i].get_or_insert_with(|| Host::new(i, self.cubic));
                h.wire.input = Some(bytes.to_vec());
                h.poll(now);
            }
            if let Some(h) = &mut self.hosts[i] {
                h.poll(now);
                for raw in h.wire.output.drain(..) {
                    if i == 1 && self.link.state == 2 {
                        self.trace.observe(&raw, elapsed);
                    }
                    side.seq += 1;
                    #[cfg(feature = "tls")]
                    let packet = self.lanes[i].seal(&raw);
                    #[cfg(not(feature = "tls"))]
                    let packet = wrap(10 + i as u8, 1, 1, side.seq, &raw);
                    assert_eq!(side.sock.send(&packet).unwrap(), packet.len());
                    self.link.packets += 1;
                }
            }
        }
        std::thread::sleep(Duration::from_micros(250));
    }
}
impl Transfer for Pair {
    fn transfer(&mut self, from: usize, data: &[u8]) -> Vec<u8> {
        assert_eq!(self.socket(from).send_slice(data).unwrap(), data.len());
        let mut dst = vec![0; data.len()];
        let mut n = 0;
        while n < data.len() {
            self.tick();
            n += self.socket(1 - from).recv_slice(&mut dst[n..]).unwrap();
        }
        dst
    }
}
pub fn run(records: usize, cubic: bool) {
    let mut pair = Pair {
        #[cfg(feature = "tls")]
        lanes: [hybrid::Lane::new(false), hybrid::Lane::new(true)],
        trace: Trace::default(),
        link: Link::new(),
        hosts: [Some(Host::new(0, cubic)), None],
        cubic,
    };
    while !pair.socket(0).may_send() || pair.hosts[1].as_mut().is_none_or(|h| !h.tcp().may_send()) {
        pair.tick();
    }
    #[cfg(feature = "tls")]
    let mut session = tls::Session::hybrid(&mut pair);
    #[cfg(not(feature = "tls"))]
    let mut session = noise::Session::new(&mut pair);
    session.send(&mut pair, 0, b"confirm");
    pair.link.state = transition(pair.link.state, false, true, false);
    assert_eq!(pair.link.state, 2);
    let start = Instant::now();
    let mut stats = Playback::new(start);
    let (mut sent, mut received, mut peak, mut used) = (0, 0, 0, 0);
    let mut buf = [0; RECORD];
    while received < records {
        while sent < records && sent - received < 8 {
            let s = pair.socket(1);
            if s.send_capacity() - s.send_queue() < buf.len() {
                break;
            }
            let data = session.encode(&[sent as u8; 16384]);
            assert_eq!(s.send_slice(&data).unwrap(), buf.len());
            peak = peak.max(s.send_queue());
            sent += 1;
        }
        pair.tick();
        while pair.socket(0).can_recv() {
            used += pair.socket(0).recv_slice(&mut buf[used..]).unwrap();
            if used == buf.len() {
                session.verify(&buf, &[received as u8; 16384]);
                stats.record();
                received += 1;
                used = 0;
            }
        }
    }
    assert_eq!(pair.link.loss, pair.link.dropped);
    #[cfg(feature = "tls")]
    if std::env::var_os("ORDER_STATS").is_some() {
        for lane in &pair.lanes {
            assert_eq!(lane.rejected, lane.stale, "unexpected rejection cause");
        }
        eprintln!(
            "{} {} {} {}",
            pair.lanes[0].late, pair.lanes[1].late, pair.lanes[0].rejected, pair.lanes[1].rejected
        );
    }
    if std::env::var_os("BURST_STATS").is_some() {
        let server = pair.hosts[1].as_ref().unwrap();
        eprintln!(
            "{}",
            server
                .pacer
                .as_ref()
                .map_or(usize::from(server.wire.burst == 1), |p| p.peak)
        );
    }
    if std::env::var_os("TRACE").is_some() {
        assert_eq!(pair.trace.sent - pair.trace.repeated, records * RECORD);
        eprintln!(
            "{} {} {} {} {}",
            pair.trace.segments,
            pair.trace.small,
            pair.trace.sent,
            pair.trace.repeated,
            pair.trace
                .first_repeat
                .map(|d| d.saturating_sub(start - pair.link.start).as_millis())
                .unwrap_or(0)
        );
    }
    println!(
        "{} {:.3} {} {} {}",
        received,
        received as f64 / 64. / start.elapsed().as_secs_f64(),
        peak,
        pair.link.packets,
        stats
    );
    std::fs::remove_dir_all(pair.link.dir).unwrap();
}

#[test]
fn rejected_datagrams_never_construct_server_tcp() {
    let mut pair = Pair {
        #[cfg(feature = "tls")]
        lanes: [hybrid::Lane::new(false), hybrid::Lane::new(true)],
        trace: Trace::default(),
        link: Link::new(),
        hosts: [None, None],
        cubic: false,
    };
    #[cfg(not(feature = "tls"))]
    let mut invalid = wrap(10, 1, 1, 1, &[0; 40]);
    #[cfg(feature = "tls")]
    let mut invalid = pair.lanes[0].seal(&hybrid::test_segment());
    invalid[HEADER] ^= 1;
    let packets = vec![invalid, wrap(10, 2, 1, 1, &[0; 40]), vec![0; LIMIT + 1]];
    #[cfg(feature = "tls")]
    let packets = {
        let mut packets = packets;
        for offset in [0, 2, 6, 7, 9, 12, 16, 20, 22, 32] {
            let mut segment = hybrid::test_segment();
            segment[offset] ^= 0x20;
            packets.push(pair.lanes[0].seal(&segment));
        }
        packets
    };
    for packet in packets {
        pair.link.p[0].sock.send(&packet).unwrap();
        assert_eq!(
            pair.link.p[1].sock.peek(&mut [0; LIMIT + 1]).unwrap(),
            packet.len()
        );
        pair.tick();
        assert!(pair.hosts[1].is_none());
        assert_eq!(pair.link.packets, 0);
        assert_eq!(Grant::load(&pair.link.dir).unwrap().floor, 0);
    }
    std::fs::remove_dir_all(pair.link.dir).unwrap();
}

#[cfg(feature = "tls")]
pub fn draft_stream(first: &[u8], mut input: impl io::Read, mut output: impl Write) {
    let mut pair = Pair {
        lanes: [hybrid::Lane::new(false), hybrid::Lane::new(true)],
        trace: Trace::default(),
        link: Link::new(),
        hosts: [Some(Host::new(0, false)), None],
        cubic: false,
    };
    while !pair.socket(0).may_send() || pair.hosts[1].as_mut().is_none_or(|h| !h.tcp().may_send()) {
        pair.tick();
    }
    output.write_all(&pair.transfer(0, first)).unwrap();
    output.flush().unwrap();
    pair.link.state = transition(pair.link.state, false, true, false);
    assert_eq!(pair.link.state, 2);
    let mut batch = vec![0; 8 * 16411];
    for _ in 0..8 {
        input.read_exact(&mut batch).unwrap();
        let (mut sent, mut received) = (0, 0);
        while received < batch.len() {
            if sent < batch.len() {
                sent += pair.socket(1).send_slice(&batch[sent..]).unwrap();
            }
            pair.tick();
            // The receive cursor never overtakes the submitted bytes.
            if pair.socket(0).can_recv() {
                received += pair
                    .socket(0)
                    .recv_slice(&mut batch[received..sent])
                    .unwrap();
            }
        }
        output.write_all(&batch).unwrap();
        output.flush().unwrap();
    }
    for from in [1, 0] {
        let mut end = [0; 27];
        input.read_exact(&mut end).unwrap();
        while pair.socket(from).send_capacity() - pair.socket(from).send_queue() < 27 {
            pair.tick();
        }
        output.write_all(&pair.transfer(from, &end)).unwrap();
        output.flush().unwrap();
    }
    assert_eq!(pair.link.loss, pair.link.dropped);
    std::fs::remove_dir_all(pair.link.dir).unwrap();
}

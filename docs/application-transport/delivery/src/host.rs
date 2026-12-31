use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet},
    phy::{self, Device, DeviceCapabilities, Medium},
    socket::tcp::{CongestionControl, Socket, SocketBuffer},
    time::Instant as Time,
    wire::{HardwareAddress, IpCidr, Ipv4Address},
};
#[derive(Default)]
struct Wire {
    burst: usize,
    input: Option<Vec<u8>>,
    output: Vec<Vec<u8>>,
}
struct Rx(Vec<u8>);
struct Tx<'a>(&'a mut Vec<Vec<u8>>);
impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl phy::TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        assert!(len <= LIMIT - COST && self.0.len() < 256);
        let mut bytes = vec![0; len];
        let result = f(&mut bytes);
        self.0.push(bytes);
        result
    }
}
impl Device for Wire {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ip;
        c.max_transmission_unit = LIMIT - COST;
        c
    }
    fn receive(&mut self, _: Time) -> Option<(Rx, Tx<'_>)> {
        Some((Rx(self.input.take()?), Tx(&mut self.output)))
    }
    fn transmit(&mut self, _: Time) -> Option<Tx<'_>> {
        // Bound independent sends per turn. Keep ingress replies live.
        if self.output.len() >= self.burst {
            return None;
        }
        Some(Tx(&mut self.output))
    }
}
// Estimate delivery from bytes retired by TCP, never from the netem settings.
#[derive(Default)]
struct Pacer {
    start_us: i64,
    acknowledged: usize,
    peak: usize,
}
impl Pacer {
    fn sample(&mut self, now: i64, retired: usize, burst: &mut usize) {
        self.acknowledged += retired;
        let span = now - self.start_us;
        if span >= 50_000 {
            // Probe above 2.5 MB/s per slot. Back off under 1.8 MB/s per slot.
            let rate = self.acknowledged * 1000 / span as usize;
            if rate >= 2500 * *burst {
                *burst = (*burst + 1).min(4);
            } else if rate < 1800 * (*burst - 1) {
                *burst -= 1;
            }
            self.acknowledged = 0;
            self.start_us = now;
        }
        self.peak = self.peak.max(*burst);
    }
}

#[test]
fn adaptive_limits() {
    let mut p = Pacer::default();
    let mut burst = 1;
    p.sample(49_999, 125_000, &mut burst);
    assert_eq!(burst, 1);
    for i in 1..=5 {
        p.sample(i * 50_000, 500_000, &mut burst);
    }
    assert_eq!(burst, 4);
    for i in 6..=10 {
        p.sample(i * 50_000, 0, &mut burst);
    }
    assert_eq!((burst, p.peak), (1, 4));
}

struct Host {
    pacer: Option<Pacer>,
    iface: Interface,
    wire: Wire,
    sockets: SocketSet<'static>,
    id: SocketHandle,
}
impl Host {
    fn configured(i: usize, congestion: CongestionControl, seed: u64) -> Self {
        let mode = std::env::var("CARRIER");
        let mut wire = Wire {
            burst: if matches!(mode.as_deref(), Ok("paced-reno" | "adaptive")) {
                1
            } else {
                usize::MAX
            },
            ..Wire::default()
        };
        let mut config = Config::new(HardwareAddress::Ip);
        config.random_seed = seed;
        let mut iface = Interface::new(config, &mut wire, Time::ZERO);
        let addr = |x| Ipv4Address::new(192, 0, 2, x);
        iface.update_ip_addrs(|a| a.push(IpCidr::new(addr(1 + i as u8).into(), 30)).unwrap());
        let depth: usize = std::env::var("WINDOW")
            .unwrap_or_else(|_| "8".into())
            .parse()
            .unwrap();
        assert!((1..=8).contains(&depth));
        let buf = |records: usize| SocketBuffer::new(vec![0; records * RECORD]);
        let receive = if std::env::var_os("RX4").is_some() {
            4
        } else {
            depth
        };
        let mut socket = Socket::new(buf(receive), buf(depth));
        socket.set_nagle_enabled(std::env::var_os("COALESCE").is_some());
        socket.set_ack_delay(
            std::env::var_os("ACK5").map(|_| smoltcp::time::Duration::from_millis(5)),
        );
        socket.set_congestion_control(congestion);
        if i == 0 {
            socket
                .connect(iface.context(), (addr(2), 5000), 5001)
                .unwrap();
        } else {
            socket.listen(5000).unwrap();
        }
        let mut sockets = SocketSet::new(vec![]);
        let id = sockets.add(socket);
        Self {
            iface,
            wire,
            pacer: (mode.as_deref() == Ok("adaptive")).then(Pacer::default),
            sockets,
            id,
        }
    }
    fn tcp(&mut self) -> &mut Socket<'static> {
        self.sockets.get_mut(self.id)
    }
    fn poll(&mut self, t: Time) {
        let before = self.pacer.is_some().then(|| self.tcp().send_queue());
        self.iface.poll(t, &mut self.wire, &mut self.sockets);
        if let Some(before) = before {
            let retired = before.saturating_sub(self.tcp().send_queue());
            self.pacer
                .as_mut()
                .unwrap()
                .sample(t.total_micros(), retired, &mut self.wire.burst);
        }
    }
}

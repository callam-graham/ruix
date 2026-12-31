// Research control only. Synthetic secrets, deterministic delivery, no sockets.
use clatter::{
    HybridHandshake, HybridHandshakeParams,
    crypto::{cipher::ChaChaPoly, dh::X25519, hash::Sha512, kem::rust_crypto_ml_kem::MlKem768},
    handshakepattern::noise_hybrid_nn_psk0,
    traits::Handshaker,
};
use hmac::{Hmac, Mac};
use kcp::Kcp;
use sha2::Sha256;
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
};

type Session = HybridHandshake<X25519, MlKem768, MlKem768, ChaChaPoly, Sha512>;
fn handshake(initiator: bool, key: u8) -> Session {
    let mut h = Session::new(HybridHandshakeParams::new(
        noise_hybrid_nn_psk0(),
        initiator,
    ))
    .unwrap();
    h.push_psk(&[key; 32]);
    h
}

const DEVICE: [u8; 16] = [5; 16];
const BUDGET: usize = 1200;
const OVERHEAD: usize = 16 + 8 + 32;
type Mac256 = Hmac<Sha256>;

#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<Vec<u8>>>>);
impl Write for Output {
    fn write(&mut self, packet: &[u8]) -> io::Result<usize> {
        assert!(packet.len() + OVERHEAD <= BUDGET);
        self.0.borrow_mut().push(packet.to_vec());
        Ok(packet.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Each emitted datagram (including KCP retransmissions) gets a fresh counter.
// Separate directional test keys. One fixed grant and conversation per run.
struct Peer {
    engine: Option<Kcp<Output>>,
    out: Output,
    tx: u64,
    last: u64,
    active: bool,
}
impl Peer {
    fn new() -> Self {
        Self {
            engine: None,
            out: Output::default(),
            tx: 0,
            last: 0,
            active: true,
        }
    }
    fn engine(&mut self) -> &mut Kcp<Output> {
        self.engine.get_or_insert_with(|| {
            let mut k = Kcp::new(1, self.out.clone());
            k.set_mtu(BUDGET - OVERHEAD).unwrap();
            k.set_interval(10);
            k
        })
    }
    fn wrap(&mut self, key: u8, data: &[u8]) -> Vec<u8> {
        self.tx = self.tx.checked_add(1).unwrap();
        let mut packet = [DEVICE.as_slice(), &self.tx.to_be_bytes(), data].concat();
        let mut mac = Mac256::new_from_slice(&[key; 32]).unwrap();
        mac.update(&packet);
        packet.extend_from_slice(&mac.finalize().into_bytes());
        packet
    }
    fn input(&mut self, key: u8, packet: &[u8]) -> bool {
        if !self.active
            || !(OVERHEAD + 24..=BUDGET).contains(&packet.len())
            || packet[..16] != DEVICE
        {
            return false;
        }
        let (data, tag) = packet.split_at(packet.len() - 32);
        let mut mac = Mac256::new_from_slice(&[key; 32]).unwrap();
        mac.update(data);
        let n = u64::from_be_bytes(data[16..24].try_into().unwrap());
        if mac.verify_slice(tag).is_err() || n <= self.last {
            return false;
        }
        self.last = n;
        self.engine().input(&data[24..]).unwrap();
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fault {
    Clean,
    LoseOpening,
    LoseFirstAck,
    LoseResponse,
    LoseData,
    Reorder,
    Duplicate,
}
struct Link {
    peers: [Peer; 2],
    now: u32,
    fault: Fault,
    affected: usize,
    largest: usize,
}
impl Link {
    fn send(&mut self, from: usize, data: &[u8]) -> Vec<u8> {
        let to = 1 - from;
        let mut dst = vec![0; data.len()];
        assert_eq!(self.peers[from].engine().send(data).unwrap(), data.len());
        for _ in 0..6000 {
            self.now += 10;
            for p in &mut self.peers {
                if let Some(k) = p.engine.as_mut() {
                    k.update(self.now).unwrap();
                }
            }
            for i in 0..2 {
                let key = 10 + i as u8;
                let raw = std::mem::take(&mut *self.peers[i].out.0.borrow_mut());
                let mut packets: Vec<_> = raw.iter().map(|p| self.peers[i].wrap(key, p)).collect();
                if self.fault == Fault::Reorder
                    && self.affected == 0
                    && packets.len() >= 2
                    && packets[..2].iter().all(|p| p.len() == BUDGET)
                {
                    packets.swap(0, 1);
                    self.affected += 1;
                }
                for packet in packets {
                    self.largest = self.largest.max(packet.len());
                    let discard = match self.fault {
                        Fault::LoseOpening => i == 0,
                        Fault::LoseFirstAck => i == 1,
                        Fault::LoseResponse => i == 1 && from == 1 && packet.len() > OVERHEAD + 24,
                        Fault::LoseData => {
                            data.len() > 32768 && i == from && packet.len() == BUDGET
                        }
                        _ => false,
                    };
                    if discard && self.affected == 0 {
                        self.affected += 1;
                        continue;
                    }
                    let receiver = &mut self.peers[1 - i];
                    let admitted = receiver.input(key, &packet);
                    if self.fault == Fault::Duplicate {
                        assert!(!receiver.input(key, &packet));
                        self.affected += 1;
                    }
                    assert!(admitted || self.fault == Fault::Reorder);
                }
            }

            if let Some(k) = &mut self.peers[to].engine
                && let Ok(n) = k.recv(&mut dst)
            {
                assert_eq!(&dst[..n], data);
                return dst;
            }
        }
        panic!("delivery deadline");
    }
}

fn run(fault: Fault) {
    let mut link = Link {
        peers: [Peer::new(), Peer::new()],
        now: 0,
        fault,
        affected: 0,
        largest: 0,
    };
    let (mut a, mut b) = (handshake(true, 7), handshake(false, 7));
    let mut buf = [0; 4096];
    let mut plain = [0; 4096];
    let first = a.write_message(&[], &mut buf).unwrap();
    let init = link.send(0, &buf[..first]);
    assert!(handshake(false, 8).read_message(&init, &mut plain).is_err());
    b.read_message(&init, &mut plain).unwrap();
    let second = b.write_message(&[], &mut buf).unwrap();
    a.read_message(&link.send(1, &buf[..second]), &mut plain)
        .unwrap();
    let handshake_packets = link.peers[0].tx + link.peers[1].tx;
    let (mut a, mut b) = (a.finalize().unwrap(), b.finalize().unwrap());
    let mut msg = vec![0; 32768 + 16];
    for dir in [0, 1] {
        let (tx, rx) = if dir == 0 {
            (&mut a, &mut b)
        } else {
            (&mut b, &mut a)
        };
        let payload = vec![dir as u8; 32768];
        let n = tx.send(&payload, &mut msg).unwrap();
        let received = link.send(dir, &msg[..n]);
        let mut decoded = vec![0; msg.len()];
        let m = rx.receive(&received, &mut decoded).unwrap();
        assert_eq!(&decoded[..m], payload);
    }
    assert!(fault == Fault::Clean || link.affected > 0);
    println!(
        "{fault:?} noise={first}/{second} handshake_packets={handshake_packets} packets={}/{} largest={} affected={}",
        link.peers[0].tx, link.peers[1].tx, link.largest, link.affected
    );
}
// Simulate a single legitimate KCP emission and exercise the gate independently.
fn controls() {
    let mut client = Peer::new();
    client.engine().send(b"control").unwrap();
    for now in [0, 10] {
        client.engine().update(now).unwrap();
    }
    let data = client.out.0.borrow_mut().pop().unwrap();
    let p = client.wrap(10, &data);
    let mut server = Peer::new();
    let mut changed = p.clone();
    changed[OVERHEAD - 32] ^= 1;
    assert!(!server.input(10, &changed));
    assert!(!server.input(11, &p));
    assert!(!server.input(10, &p[..OVERHEAD]));
    assert!(!server.input(10, &[0; BUDGET + 1]));
    server.active = false;
    assert!(!server.input(10, &p));
    assert!(server.engine.is_none() && server.last == 0 && server.out.0.borrow().is_empty());
    server.active = true;
    assert!(server.input(10, &p));
    assert!(!server.input(10, &p));
    // Negative control. Forgetting replay state while retaining keys admits the old packet.
    assert!(Peer::new().input(10, &p));
    let mut restored = Peer::new();
    restored.last = server.last;
    assert!(!restored.input(10, &p));
    assert!(restored.engine.is_none());
    println!("gate rejects before engine creation, replay accepted after cold reset");
}

fn main() {
    controls();
    for mode in [
        Fault::Clean,
        Fault::LoseOpening,
        Fault::LoseFirstAck,
        Fault::LoseResponse,
        Fault::LoseData,
        Fault::Reorder,
        Fault::Duplicate,
    ] {
        run(mode);
    }
}

// Single provisioned grant, reserved session, fixed source. The ordered
// pair represents one complete opening in memory, with no partial state.
use super::{Digest, Hmac, Mac, Result, Secret, Sha256, context, expand, extract_key};

include!("../../../../../crates/connect/src/private_tls/decision.rs");
include!("../../../../../crates/connect/src/fixed/window.rs");
macro_rules! executable { ($($item:item)*) => { $($item)* }; }
admission!(executable);
frame_decisions!(executable);

pub(super) fn envelope_key(secret: &Secret, session: u64) -> Secret {
    let hash = Sha256::digest(context(session));
    expand(&extract_key(&hash, &**secret), b"client envelope", &hash)
}

pub(super) fn packets(secret: &Secret, session: u64, flight: &[u8]) -> [Vec<u8>; 2] {
    let key = envelope_key(secret, session);
    let (first, last) = flight.split_at(1126);
    let mut number = 0u64;
    [first, last].map(|payload| {
        number += 1;
        let mut packet = vec![2, 0];
        packet.extend([4; 16]);
        packet.extend(1u64.to_be_bytes());
        packet.extend(session.to_be_bytes());
        packet.extend(number.to_be_bytes());
        packet.extend(payload);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*key).unwrap();
        mac.update(&packet);
        packet.extend(mac.finalize().into_bytes());
        packet
    })
}

pub(super) struct Gate {
    pub(super) floor: u64,
    pub(super) session: u64,
    pub(super) current: bool,
}

impl Gate {
    // Only this continuation can construct the server or start KEM work.
    // No buffering, response or state change on rejection.
    pub(super) fn admit<T>(
        &mut self,
        secret: &Secret,
        packets: [&[u8]; 2],
        start: impl FnOnce(Vec<u8>) -> Result<T>,
    ) -> Result<T> {
        if !self.current || self.session <= self.floor {
            return Err(());
        }
        if packets
            .iter()
            .zip([1200, 199])
            .any(|(packet, size)| !bounded(packet.len()) || packet.len() != size)
        {
            return Err(());
        }
        let key = envelope_key(secret, self.session);
        let mut high = 0;
        let mut slots = [0; 64];
        for (i, packet) in packets.iter().enumerate() {
            let (body, tag) = packet.split_at(packet.len() - 32);
            let mut mac = Hmac::<Sha256>::new_from_slice(&*key).unwrap();
            mac.update(body);
            let valid = mac.verify_slice(tag).is_ok();
            let number = u64::from_be_bytes(body[34..42].try_into().unwrap());
            let bound = body[..2] == [2, 0]
                && body[2..18] == [4; 16]
                && body[18..26] == 1u64.to_be_bytes()
                && body[26..34] == self.session.to_be_bytes()
                && number == i as u64 + 1;
            let slot = &mut slots[(number % 64) as usize];
            if !accept(valid, bound, high, *slot, number) {
                return Err(());
            }
            *slot = number;
            high = high.max(number);
        }
        if packets[0][42..45] != [1, 4, 224] {
            return Err(());
        }
        let next = advance(self.current, self.floor, self.session, 1251);
        if next <= self.floor {
            return Err(());
        }
        self.floor = next;
        let mut flight = Vec::with_capacity(1251);
        for packet in packets {
            flight.extend_from_slice(&packet[42..packet.len() - 32]);
        }
        start(flight)
    }
}

#[test]
fn only_complete_fresh_openings_start_work() {
    let key = Secret::new([9; 32]);
    let mut flight = [0; 1251];
    flight[..3].copy_from_slice(&[1, 4, 224]);
    let [a, b] = packets(&key, 1, &flight);
    let mut gate = Gate {
        floor: 0,
        session: 1,
        current: true,
    };
    let reject = |_: Vec<u8>| -> Result<()> { panic!("rejected input reached server") };
    for (n, packet) in [&a, &b].into_iter().enumerate() {
        let mut copy = packet.clone();
        for i in 0..packet.len() {
            let pair = |p| {
                if n == 0 {
                    [p, b.as_slice()]
                } else {
                    [a.as_slice(), p]
                }
            };
            assert!(gate.admit(&key, pair(&packet[..i]), reject).is_err());
            copy[i] ^= 1;
            assert!(gate.admit(&key, pair(&copy), reject).is_err());
            copy[i] ^= 1;
        }
    }
    assert!(gate.admit(&key, [&b, &a], reject).is_err());
    assert!(gate.admit(&key, [&a, &a], reject).is_err());
    // A valid MAC cannot authorize a different binding or flight type.
    for offset in [0, 1, 2, 18, 26, 34, 42, 43] {
        let mut altered = a.clone();
        altered[offset] ^= 1;
        let (body, tag) = altered.split_at_mut(a.len() - 32);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*envelope_key(&key, 1)).unwrap();
        mac.update(body);
        tag.copy_from_slice(&mac.finalize().into_bytes());
        assert!(gate.admit(&key, [&altered, &b], reject).is_err());
    }
    gate.current = false;
    assert!(gate.admit(&key, [&a, &b], reject).is_err());
    gate.current = true;
    assert_eq!(gate.floor, 0);
    assert_eq!(gate.admit(&key, [&a, &b], Ok).unwrap(), flight);
    assert_eq!(gate.floor, 1);
    assert!(gate.admit(&key, [&a, &b], reject).is_err());
}

#[test]
fn failure_after_admission_consumes_session() {
    let key = Secret::new([9; 32]);
    let mut flight = [0; 1251];
    flight[..3].copy_from_slice(&[1, 4, 224]);
    let [a, b] = packets(&key, 1, &flight);
    let mut gate = Gate {
        floor: 0,
        session: 1,
        current: true,
    };
    assert!(gate.admit(&key, [&a, &b], |_| Err::<(), _>(())).is_err());
    assert_eq!(gate.floor, 1);
    assert!(gate.admit(&key, [&a, &b], Ok).is_err());
}

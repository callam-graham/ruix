// Deterministic impairment inside the disposable peers. Never alter host qdiscs.
use crate::handshake::{Channel, network::FlightSocket};
use ruix_transport::{Receiver, Recovery, Sender};
use std::time::{Duration, Instant};

const RECORDS: u64 = 64;
const SIZE: usize = 1024;
fn content(seed: &[u8], index: u64) -> Vec<u8> {
    seed.iter()
        .cycle()
        .take(SIZE)
        .map(|b| b ^ (index as u8))
        .collect()
}

pub(super) fn send(wire: &mut FlightSocket, ch: &mut Channel, seed: &[u8]) {
    let mut tx = Sender::new(8, 16).unwrap();
    let mut held = None;
    let mut repairs = 0;
    let deadline = Instant::now() + Duration::from_secs(12);
    while tx.next() < RECORDS || !tx.is_empty() {
        assert!(Instant::now() < deadline);
        while tx.next() < RECORDS && tx.can_send() {
            let n = tx.next();
            let mut frame = n.to_be_bytes().to_vec();
            frame.extend(ch.seal(6 + n, true, Some(&content(seed, n))).unwrap());
            let raw = tx.enqueue(frame).unwrap();
            match n {
                0 => held = Some(raw.to_vec()),
                1 => {
                    wire.send(raw).unwrap();
                    wire.send(&held.take().unwrap()).unwrap();
                }
                2 | 17 | 32 | 33 | 58 => {}
                12 => {
                    wire.send(raw).unwrap();
                    wire.send(raw).unwrap();
                }
                _ => wire.send(raw).unwrap(),
            }
        }
        if let Some(ack) = wire.poll_frame(16).unwrap() {
            assert_eq!(ack.len(), 16);
            tx.ack(
                u64::from_be_bytes(ack[..8].try_into().unwrap()),
                u64::from_be_bytes(ack[8..].try_into().unwrap()),
            );
        }
        if let Some(retry) = tx.retry(Recovery::Selective).unwrap() {
            repairs += 1;
            wire.send(retry.bytes).unwrap();
        }
    }
    assert!(repairs >= 5);
    wire.send(b"done").unwrap();
}

pub(super) fn receive(wire: &mut FlightSocket, ch: &mut Channel, seed: &[u8]) {
    let mut rx = Receiver::default();
    let mut delivered = 0;
    let mut ack_count = 0;
    let mut reordered = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        assert!(Instant::now() < deadline);
        let Some(raw) = wire.poll_frame(8 + SIZE + 27).unwrap() else {
            continue;
        };
        if raw == b"done" {
            break;
        }
        let n = u64::from_be_bytes(raw[..8].try_into().unwrap());
        assert!(n < RECORDS);
        reordered |= n > rx.base();
        let mask = rx.data(n, &raw[8..], |record| {
            let got = ch.open(6 + delivered, true, record).unwrap().unwrap();
            assert_eq!(got.as_slice(), content(seed, delivered));
            delivered += 1;
        });
        ack_count += 1;
        if matches!(ack_count, 2 | 7 | 21) {
            continue;
        }
        let mut ack = rx.base().to_be_bytes().to_vec();
        ack.extend(mask.to_be_bytes());
        wire.send(&ack).unwrap();
    }
    assert!(reordered);
    assert_eq!(delivered, RECORDS);
    assert_eq!(rx.base(), RECORDS);
}

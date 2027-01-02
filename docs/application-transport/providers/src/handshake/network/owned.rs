// One bounded downstream stream after confirmation. Each retry receives
// a fresh authenticated envelope around the original ciphertext chunk.
use super::*;
use ruix_transport::{Receiver, Recovery, Sender};
use std::collections::VecDeque;
fn frame(kind: u8, n: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend(n.to_be_bytes());
    out.extend(bytes);
    out
}
pub(super) fn run(lab: &mut Lab, mut a: Channel, mut b: Channel, start: Instant, case: &str) {
    let now = || 5 + start.elapsed().as_millis() as u64;
    let handshake = now() - 5;
    let req = lab
        .deliver(false, a.seal(now(), true, Some(b"stream")).unwrap())
        .unwrap();
    assert_eq!(
        b.open(now(), true, &req).unwrap().unwrap().as_slice(),
        b"stream"
    );
    let cap = if std::env::var("OWNED_WINDOW").as_deref() == Ok("32") {
        32
    } else {
        8
    };
    let lanes = lab.dirs.as_mut().unwrap();
    let Stats {
        got,
        rate,
        gap,
        stalls,
        ..
    } = Bulk {
        sockets: &lab.sockets,
        lanes,
        cap,
        paced: false,
        wide: false,
    }
    .run(&mut a, &mut b, now, case);
    // Resume the fixture's raw batch numbering after the final cumulative ACK.
    for lane in lanes {
        lane.consumed = lane.sent;
    }
    for s in &lab.sockets {
        s.set_nonblocking(false).unwrap();
    }
    for server in [true, false] {
        let (from, to) = if server {
            (&mut b, &mut a)
        } else {
            (&mut a, &mut b)
        };
        let end = lab
            .deliver(server, from.seal(now(), true, None).unwrap())
            .unwrap();
        assert!(to.open(now(), true, &end).unwrap().is_none());
    }
    let packets: u64 = lab.dirs.as_ref().unwrap().iter().map(|d| d.sent).sum();
    println!("stream {case} {handshake} {got} {rate:.3} {gap} {stalls} {packets}");
}
mod peers;
pub(super) mod session;
struct Stats {
    got: usize,
    rate: f64,
    gap: u128,
    stalls: usize,
    peak: u64,
    retries: usize,
    losses: usize,
}
struct Bulk<'a> {
    sockets: &'a [UdpSocket; 2],
    lanes: &'a mut [Direction; 2],
    cap: u64,
    paced: bool,
    wide: bool,
}
impl Bulk<'_> {
    fn run(self, a: &mut Channel, b: &mut Channel, now: impl Fn() -> u64, case: &str) -> Stats {
        let Self {
            sockets,
            lanes,
            cap,
            paced,
            wide,
        } = self;
        for s in sockets {
            s.set_nonblocking(true).unwrap();
        }
        let mut tx = Sender::new(if paced { 8 } else { cap }, cap).unwrap();
        let mut rx = Receiver::default();
        let (mut sent, mut got, mut large, mut dropped) = (0, 0, 0, false);
        let mut pending = VecDeque::new();
        let mut record = Vec::with_capacity(MAX);
        let begin = Instant::now();
        let (mut last, mut gap, mut stalls) = (begin, 0, 0);
        let send = |lane: &mut Direction, index: usize, data: &[u8]| {
            sockets[index].send(&lane.seal(data).unwrap()).unwrap();
        };
        let mut due = begin;
        let mut peak = tx.window();
        let mut low = f64::INFINITY;
        let mut adjust = begin;
        let mut retries = 0;
        let mut losses = 0;
        let mut target = 64;
        let mut cancel_sent = false;
        while got < target || !tx.is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(90));
            if let Some(retry) = tx.retry(Recovery::Head).unwrap() {
                retries += 1;
                eprintln!(
                    "event {} {}",
                    if retry.fast { "fast" } else { "rto" },
                    retry.index
                );
                send(&mut lanes[1], 1, retry.bytes);
            }
            while (!paced || Instant::now() >= due) && tx.can_send() {
                if pending.is_empty() && sent < target {
                    let bytes = b.seal(now(), true, Some(&[sent as u8; 16384])).unwrap();
                    pending.extend(
                        bytes
                            .chunks(if wide { 1093 } else { CHUNK - 9 })
                            .map(Vec::from),
                    );
                    sent += 1;
                }
                let Some(data) = pending.pop_front() else {
                    break;
                };
                let bytes = frame(1, tx.next(), &data);
                send(&mut lanes[1], 1, tx.enqueue(bytes).unwrap());
                if paced {
                    let us = if tx.rtt() == 0. {
                        20000
                    } else {
                        (tx.rtt() * 1e6).min(3200000.) as u64
                    };
                    let spacing =
                        Duration::from_micros(super::super::ordered::pace(tx.window(), us));
                    due = (due + spacing).max(Instant::now());
                }
            }
            for i in 0..2 {
                for _ in 0..64 {
                    let mut buf = [0; 1201];
                    let size = match sockets[i].recv(&mut buf) {
                        Ok(n) => n,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => panic!("{e}"),
                    };
                    if i == 0 && size > 1000 {
                        large += 1;
                        if (case == "burst" && (100..=103).contains(&large))
                            || matches!((case, large), ("loss", 1) | ("middle", 400))
                        {
                            dropped = true;
                            losses += 1;
                            continue;
                        }
                    }
                    let Some(raw) = authenticate(&mut lanes[1 - i], &buf[..size], |p| {
                        (wide && i == 1 && p.len() == 34 && p[0] == 5)
                            || p.len() >= 10
                                && p[0] == 1 + i as u8
                                && (i == 0 || p.len() == if wide { 17 } else { 13 })
                    }) else {
                        continue;
                    };
                    if raw[0] == 5 {
                        assert_eq!(
                            b.open(now(), true, &raw[1..]).unwrap().unwrap().as_slice(),
                            b"cancel"
                        );
                        target = sent;
                        continue;
                    }
                    let n = u64::from_be_bytes(raw[1..9].try_into().unwrap());
                    if i == 1 {
                        let previous = tx.window();
                        let base = tx.base();
                        tx.ack(
                            n,
                            if wide {
                                u64::from_be_bytes(raw[9..].try_into().unwrap())
                            } else {
                                u32::from_be_bytes(raw[9..].try_into().unwrap()).into()
                            },
                        );
                        if paced && tx.base() > base && tx.rtt() > 0. {
                            low = low.min(tx.rtt());
                            if tx.rtt() > low * 1.3 {
                                tx.set_window(previous);
                                if Instant::now() >= adjust {
                                    tx.set_window(super::super::ordered::congested(previous));
                                    adjust = Instant::now() + Duration::from_secs_f64(tx.rtt());
                                }
                            }
                            peak = peak.max(tx.window());
                        }
                        continue;
                    }
                    let mask = rx.data(n, &raw[9..], |chunk| {
                        assert!(record.len() + chunk.len() <= MAX);
                        record.extend_from_slice(chunk);
                        if record.len() == MAX {
                            assert_eq!(
                                a.open(now(), true, &record).unwrap().unwrap().as_slice(),
                                [got as u8; 16384]
                            );
                            let delta = last.elapsed().as_millis();
                            gap = gap.max(delta);
                            stalls += usize::from(delta >= 250);
                            last = Instant::now();
                            got += 1;

                            record.clear();
                        }
                    });
                    if case == "cancel" && got >= 8 && !cancel_sent {
                        let mut request = vec![5];
                        request.extend(a.seal(now(), true, Some(b"cancel")).unwrap());
                        send(&mut lanes[0], 0, &request);
                        cancel_sent = true;
                    }
                    let bytes = mask.to_be_bytes();
                    send(
                        &mut lanes[0],
                        0,
                        &frame(2, rx.base(), &bytes[if wide { 0 } else { 4 }..]),
                    );
                }
            }
            std::thread::sleep(Duration::from_micros(if paced { 75 } else { 250 }));
        }
        assert_eq!(dropped, matches!(case, "burst" | "loss" | "middle"));
        assert_eq!((got, rx.base()), (target, tx.base()));

        assert_eq!(
            losses,
            match case {
                "burst" => 4,
                "middle" | "loss" => 1,
                _ => 0,
            }
        );
        if case == "cancel" {
            assert!(got < 64);
        }
        Stats {
            got,
            rate: got as f64 / 64. / last.duration_since(begin).as_secs_f64(),
            gap,
            stalls,
            peak,
            retries,
            losses,
        }
    }
}

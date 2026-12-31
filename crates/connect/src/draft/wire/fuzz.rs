// Shared by deterministic cargo tests and the isolated libFuzzer binary.
use super::*;

pub(crate) fn exercise(data: &[u8]) {
    let Some((&control, input)) = data.split_first() else {
        return;
    };
    let mut s = Session::start(control & 1 != 0, 0, false).unwrap();
    let stage = (control >> 1) % 5;
    for kind in 1..=stage {
        let len = match kind {
            1 => 1248,
            2 => 1152,
            _ => 32,
        };
        let send = s.client == (kind % 2 == 1);
        assert!(s.apply(0, true, true, Event::Flight { send, kind, len }));
    }

    let mut scratch = [0u8; MAX];
    let mut remaining = input;
    let parsed = read(&s, &mut remaining, &mut scratch);
    let expected = parsed.is_ok() && control & 128 == 0;
    if let Ok(msg) = parsed {
        let mut encoded = Vec::new();
        msg.write(&mut encoded).unwrap();
        assert_eq!(encoded, &input[..input.len() - remaining.len()]);
        let mut peer = Session {
            client: !s.client,
            ..s
        };
        if let Message::Record {
            seq,
            close,
            ciphertext,
            ..
        } = &msg
        {
            assert_eq!(
                peer.preview_send(0, true, ciphertext.len() as u64, *close),
                Some(*seq)
            );
        }
        assert!(send(&mut peer, 0, true, &msg, io::sink()));
    }
    let mut receiver = s;
    let accepted = receive(&mut receiver, 0, true, input, &mut scratch, |_| {
        control & 128 == 0
    });
    assert_eq!(accepted, expected);
    if !accepted {
        assert!(receiver.failed);
    }

    if stage == 4 {
        let exact = remaining.is_empty();
        let close = input.first() == Some(&6);
        let verdict = receiver.settle_record(0, false, accepted, exact, control & 128 == 0, close);
        let ok = expected && exact;
        assert_eq!(verdict, (ok, ok, ok && !close));
    }

    let mut now = 0;
    for &[op, a, b, c] in input.as_chunks::<4>().0.iter().take(128) {
        let send = a & 1 != 0;
        let d = if send { s.tx } else { s.rx };
        let n = u16::from_be_bytes([b, c]) as u64;
        let event = match op % 12 {
            0 => Event::Flight {
                send,
                kind: a >> 1,
                len: n,
            },
            1..=3 => Event::Record {
                send,
                seq: d.next,
                len: n,
                close: false,
            },
            4 => Event::Record {
                send,
                seq: d.next,
                len: 0,
                close: true,
            },
            5 => Event::Drain(send),
            6 => Event::Packet(send),
            7 => Event::NewTurn,
            8 => {
                now += n;
                Event::Tick
            }
            9 => Event::Record {
                send,
                seq: n,
                len: 1,
                close: false,
            },
            10 => {
                now = n;
                Event::Tick
            }
            _ => Event::Abort,
        };
        let terminal = s.failed || s.finished();
        let ok = s.apply(now, op != 255, a != 255, event);
        assert!(!ok || !terminal);
        assert!(ok || s.failed || s.finished());
        assert!(s.held <= 1_048_576 && s.held == 16411 * (s.tx.queued + s.rx.queued));
        assert!(s.received_this_turn <= 64 && s.completed <= 4);
        if s.failed {
            assert_eq!(s.held, 0);
        }
    }
}

#[test]
fn reproducible_mutations() {
    let mut seed = 0xdeadbeefu32;
    for control in 0..=255 {
        let mut bytes = [0; 257];
        bytes[0] = control;
        for b in &mut bytes[1..] {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *b = seed as u8;
        }
        for size in [1, 3, 4, 12, 28, 64, 257] {
            exercise(&bytes[..size]);
        }
    }
}

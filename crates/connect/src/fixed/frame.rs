include!("envelope.rs");

fn pair() -> (Sender, Receiver) {
    let channel = || Channel::new(&[7; 32], false, [1; 16], 2, 3);
    (
        Sender {
            channel: channel(),
            last: 0,
        },
        Receiver {
            channel: channel(),
            high: 0,
            slots: [0; 64],
        },
    )
}
#[test]
fn invalid_inputs_leave_window_untouched() {
    let (mut tx, mut rx) = pair();
    let good = tx.seal(&[8; 1126]).unwrap();
    for end in 0..good.len() {
        assert!(rx.open(&good[..end], true).is_none());
    }
    let mut altered = good.clone();
    for i in 0..good.len() {
        altered[i] ^= 1;
        assert!(rx.open(&altered, true).is_none());
        altered[i] ^= 1;
    }
    altered.push(0);
    assert!(rx.open(&altered, true).is_none());
    assert!(rx.open(&good, false).is_none());
    for offset in [0, 1, 2, 18, 26] {
        let mut other = pair().0;
        other.channel.prefix[offset] ^= 1;
        assert!(rx.open(&other.seal(b"x").unwrap(), true).is_none());
    }
    let mut other = pair().0;
    other.channel.key = PKey::hmac(&[9; 32]).unwrap();
    assert!(rx.open(&other.seal(b"x").unwrap(), true).is_none());
    assert_eq!((rx.high, rx.slots), (0, [0; 64]));
    assert_eq!(rx.open(&good, true), Some(&[8; 1126][..]));
}
#[test]
fn reordering_matches_reference_window() {
    let (mut tx, mut rx) = pair();
    let frames: Vec<_> = (0..512).map(|_| tx.seal(b"x").unwrap()).collect();
    let mut seen = std::collections::BTreeSet::new();
    for n in [65, 1, 2, 2, 64, 128, 65, 127, 129]
        .into_iter()
        .chain((0..4096).map(|i| 1 + (i / 10 + 37 * i % 100)))
    {
        let high = seen.last().copied().unwrap_or(0);
        let expected = n + 64 > high && seen.insert(n);
        assert_eq!(rx.open(&frames[n - 1], true).is_some(), expected);
    }
}
#[test]
fn counter_and_size_limits() {
    let (mut tx, mut rx) = pair();
    assert!(tx.seal(&[]).is_none() && tx.seal(&[0; 1127]).is_none());
    assert_eq!(tx.last, 0);
    tx.last = u64::MAX - 1;
    let last = tx.seal(b"x").unwrap();
    assert!(tx.seal(b"x").is_none());
    assert!(rx.open(&last, true).is_some());
    assert!(rx.open(&last, true).is_none());
}

#[test]
fn independent_envelope_vector() {
    // Python struct.pack("!BB16sQQQ", 1,0,b"\x01"*16,2,3,1) + b"ruix",
    // then hmac.digest(b"\x07"*32, body, "sha256").
    let expected = [
        1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0,
        0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 1, 114, 117, 105, 120, 136, 16, 175, 110, 248, 186, 12,
        201, 97, 26, 226, 8, 131, 79, 219, 232, 237, 43, 243, 96, 27, 148, 160, 67, 61, 208, 7,
        209, 253, 255, 88, 119,
    ];
    let (mut tx, mut rx) = pair();
    assert_eq!(tx.seal(b"ruix").unwrap(), expected);
    assert_eq!(rx.open(&expected, true), Some(&b"ruix"[..]));
}
mod profile;

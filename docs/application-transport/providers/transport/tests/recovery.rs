use ruix_transport::{Error, Receiver, Recovery, Sender};

#[test]
fn selective_repairs_only_holes_with_three_later_receipts() {
    // Exhaust all loss patterns in a twelve-chunk flight.
    for mask in (0u64..4096).step_by(2) {
        let mut tx = Sender::new(12, 12).unwrap();
        for i in 0..12 {
            tx.enqueue(vec![i]).unwrap();
        }
        tx.ack(0, mask);
        let mut repaired = 0;
        while let Some(r) = tx.retry(Recovery::Selective).unwrap() {
            assert!(r.fast);
            assert_eq!(r.bytes, [r.index as u8]);
            assert_eq!(repaired & (1 << r.index), 0);
            repaired |= 1 << r.index;
        }
        for i in 0..12 {
            let missing = mask & (1 << i) == 0;
            let supported = (mask >> (i + 1)).count_ones() >= 3;
            assert_eq!(repaired & (1 << i) != 0, missing && supported);
        }
        assert_eq!(tx.window(), if repaired == 0 { 12 } else { 6 });
        tx.ack(12, 0);
        assert!(tx.is_empty());
    }
}

#[test]
fn full_width_burst_drains_exactly_once() {
    let mut tx = Sender::new(64, 64).unwrap();
    let mut rx = Receiver::default();
    let mut got = Vec::new();
    let mut emit = |p: &[u8]| got.extend_from_slice(p);
    for i in 0..64 {
        let p = tx.enqueue(vec![i]).unwrap();
        if !(3..=60).contains(&i) {
            let ack = rx.data(i.into(), p, &mut emit);
            tx.ack(rx.base(), ack);
        }
    }
    for n in 3..=60 {
        let retry = tx.retry(Recovery::Selective).unwrap().unwrap();
        assert_eq!(retry.index, n);
        let ack = rx.data(n, retry.bytes, &mut emit);
        tx.ack(rx.base(), ack);
    }
    assert!(tx.is_empty());
    assert_eq!(got, (0..64).collect::<Vec<u8>>());
}

#[test]
fn admission_bounds_do_not_advance_sequence() {
    assert!(Sender::new(0, 1).is_err());
    assert!(Sender::new(2, 1).is_err());
    assert!(Sender::new(1, 65).is_err());
    let mut tx = Sender::new(1, 1).unwrap();
    for n in [0, 1127] {
        assert_eq!(tx.enqueue(vec![0; n]), Err(Error::InvalidLength));
    }
    assert_eq!(tx.next(), 0);
    tx.enqueue(vec![1; 1126]).unwrap();
    assert_eq!(tx.enqueue(vec![2]), Err(Error::WindowFull));
    assert_eq!(tx.next(), 1);
}

#[test]
fn a_reported_receipt_cannot_become_the_next_gap() {
    let mut sender = Sender::new(8, 8).unwrap();
    for i in 0..8 {
        sender.enqueue(vec![i]).unwrap();
    }
    sender.ack(0, 0b1110);
    sender.ack(1, 0); // Chunk one was already reported received.
    assert_eq!(sender.base(), 0);
    assert_eq!(sender.retry(Recovery::Selective).unwrap().unwrap().index, 0);
    sender.ack(4, 0);
    assert_eq!(sender.base(), 4);
    sender.ack(2, 0);
    assert_eq!(sender.base(), 4);
}

#[test]
fn guarded_growth_preserves_cuts_and_expires() {
    use ruix_transport::policy::guarded_growth;
    let mut window = 10;
    for rounds in (1..=16).rev() {
        assert_eq!(guarded_growth(window, 5, rounds), 5);
        window = guarded_growth(window, 64, rounds);
    }
    assert_eq!(window, 18);
    assert_eq!(guarded_growth(window, 64, 0), 64);
}

use super::*;
use Event::*;

pub(super) fn open(client: bool) -> Session {
    let mut s = Session::start(client, 31, false).unwrap();
    for (kind, len) in [(1, 1248), (2, 1152), (3, 32), (4, 32)] {
        let send = client == (kind % 2 == 1);
        assert!(s.apply(0, true, true, Flight { send, kind, len }));
    }
    s
}

fn data(seq: u64) -> Event {
    Record {
        send: true,
        seq,
        len: 16384,
        close: false,
    }
}
fn close(send: bool, seq: u64) -> Event {
    Record {
        send,
        seq,
        len: 0,
        close: true,
    }
}

#[test]
fn both_roles_and_ordered_shutdown() {
    for client in [true, false] {
        let mut s = open(client);
        assert_eq!(s.preview_send(1, false, 1, false), None);
        assert_eq!(s.preview_send(1, true, 16384, false), Some(0));
        assert!(s.apply(1, true, true, data(0)));
        assert!(s.apply(2, true, true, close(false, 0)));
        assert!(s.apply(3, true, true, close(true, 1)));
        assert!(!s.finished());
        for send in [true, false, true] {
            assert!(s.settle_record(4, send, true, true, true, true).0);
        }
        assert!(s.finished());
        assert!(!s.apply(5, true, true, data(2)));
        assert!(s.finished());
    }
}

#[test]
fn malformed_flights_and_early_data_are_terminal() {
    for event in [
        Flight {
            send: false,
            kind: 1,
            len: 1248,
        },
        Flight {
            send: true,
            kind: 1,
            len: 1247,
        },
        Flight {
            send: true,
            kind: 3,
            len: 32,
        },
        data(0),
        Abort,
    ] {
        let mut s = Session::start(true, 0, false).unwrap();
        assert!(!s.apply(0, true, true, event));
        assert!(!s.apply(
            1,
            true,
            true,
            Flight {
                send: true,
                kind: 1,
                len: 1248
            }
        ));
        assert!(s.failed);
    }
}

#[test]
fn failed_operations_erase_queue_charges() {
    for (current, valid, event) in [
        (false, true, Drain(true)),
        (true, false, data(1)),
        (true, true, data(0)),
        (true, true, Abort),
        (true, true, data(2)),
    ] {
        let mut s = open(false);
        assert_eq!(s.preview_send(1, false, 1, false), None);
        assert_eq!(s.preview_send(1, true, 16384, false), Some(0));
        assert!(s.apply(1, true, true, data(0)));
        assert!(!s.apply(2, current, valid, event));
        assert!(s.failed && s.held == 0 && s.tx.queued == 0 && s.rx.queued == 0);
        assert!(!s.apply(3, true, true, Tick));
    }
}

#[test]
fn absolute_idle_close_and_rollback() {
    let mut s = initial(false);
    assert!(s.apply(9999, true, true, Tick));
    assert!(!s.apply(10000, true, true, Tick));
    let mut s = open(true);
    assert!(s.apply(59999, true, true, Packet(true)));
    assert!(!s.apply(60000, true, true, Tick));
    let mut s = open(true);
    assert!(s.apply(10, true, true, close(false, 0)));
    assert!(s.apply(5009, true, true, data(0)));
    assert!(!s.apply(5010, true, true, close(true, 1)));
    let mut s = open(true);
    assert!(s.apply(2, true, true, Tick));
    assert!(!s.apply(1, true, true, Tick));
    let mut s = open(true);
    for i in 1..=90 {
        assert!(s.apply(i * 39999, true, true, data(i - 1)));
        assert!(s.apply(i * 39999, true, true, Drain(true)));
    }
    assert!(!s.apply(3_600_000, true, true, Tick));
}

#[test]
fn allocation_and_packet_limits() {
    assert!(Session::start(true, 32, false).is_none());
    assert!(Session::start(true, 1, true).is_none());
    assert!(room(7, 1048575, 1));
    assert!(!room(0, 1048575, 2));
    assert!(!room(0, u64::MAX, 1));
    let mut s = open(false);
    for i in 0..8 {
        assert!(s.apply(0, true, true, data(i)));
    }
    assert!(!s.apply(0, true, true, data(8)));
    let mut s = open(true);
    for _ in 0..64 {
        assert!(s.apply(0, true, true, Packet(true)));
    }
    assert!(s.apply(0, true, true, Packet(false)));
    assert!(s.apply(0, true, true, NewTurn));
    for _ in 0..64 {
        assert!(s.apply(0, true, true, Packet(true)));
    }
    assert!(!s.apply(0, true, true, Packet(true)));
    let mut s = open(true);
    s.tx.packets = (1 << 32) - 1;
    assert!(s.apply(0, true, true, Packet(false)));
    assert!(!s.apply(0, true, true, Packet(false)));
}

#[test]
fn reserve_close_and_reject_half_closed_data() {
    assert!(fits(1048574, (1 << 33) - 1, 1, false));
    assert!(fits(1048575, 1 << 33, 0, true));
    assert!(!fits(1048575, 0, 1, false));
    assert!(!fits(1, 1 << 33, 1, false));
    assert!(!fits(1, 0, u64::MAX, false));
    let mut s = open(true);
    assert!(s.apply(0, true, true, close(true, 0)));
    assert!(!s.apply(0, true, true, data(1)));
}

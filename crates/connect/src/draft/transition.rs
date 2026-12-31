// Pure transition shared by the test harness and Verus. Reserve one full
// record slot per queued message, so no payload or heap queue is needed.
macro_rules! controller_types {
    ($emit:ident) => {
        $emit! {
            #[derive(Clone, Copy)]
            enum Event {
                Flight { send: bool, kind: u8, len: u64 },
                Record { send: bool, seq: u64, len: u64, close: bool },
                Drain(bool), Packet(bool), NewTurn, Tick, Abort,
            }
            #[derive(Clone, Copy)]
            struct Direction {
                next: u64, bytes: u64, packets: u64, closed: bool, queued: u64,
            }
            #[derive(Clone, Copy)]
            pub(crate) struct Session {
                client: bool, failed: bool, completed: u8,
                seen: u64, progress: u64, since: u64,
                received_this_turn: u64, held: u64, tx: Direction, rx: Direction,
            }
        }
    };
}

macro_rules! controller {
    ($emit:ident) => {
        $emit! {
            fn initial(client: bool) -> Session {
                let empty = Direction { next: 0, bytes: 0, packets: 0, closed: false, queued: 0 };
                Session { client, failed: false, completed: 0, seen: 0, progress: 0, since: 0,
                    received_this_turn: 0, held: 0, tx: empty, rx: empty }
            }

            fn finished(s: Session) -> bool {
                !s.failed && s.tx.closed && s.rx.closed && s.held == 0
            }

            fn transition(s: Session, now: u64, current: bool, valid: bool, event: Event)
                -> (Session, bool) {
                if s.failed || finished(s) {
                    return (s, false);
                }
                let dead = (Session { failed: true, ..initial(s.client) }, false);
                let closing = s.tx.closed || s.rx.closed;
                if !current || !valid || !timely(now, s.seen, s.progress, s.completed == 4, closing, s.since) {
                    return dead;
                }
                let mut t = s;
                t.seen = now;
                match event {
                    Event::Flight { send, kind, len } => {
                        if !flight(s.completed, s.client, send, kind, len) { return dead; }
                        t.completed = kind;
                        t.progress = now;
                    }
                    Event::Record { send, seq, len, close } => {
                        let mut d = if send { s.tx } else { s.rx };
                        if s.completed != 4 || d.closed || d.next != seq
                            || !fits(seq, d.bytes, len, close) || !room(d.queued, s.held, 16411) {
                            return dead;
                        }
                        d.queued += 1;
                        d.next += 1;
                        d.bytes += len;
                        d.closed = close;
                        if send { t.tx = d; } else { t.rx = d; }
                        t.held += 16411;
                        if close && !closing { t.since = now; }
                        t.progress = now;
                    }
                    Event::Drain(send) => {
                        let mut d = if send { s.tx } else { s.rx };
                        if d.queued == 0 { return dead; }
                        d.queued -= 1;
                        if send { t.tx = d; } else { t.rx = d; }
                        t.held -= 16411;
                    }
                    Event::Packet(incoming) => {
                        let mut d = if incoming { s.rx } else { s.tx };
                        if !packet(d.packets, s.received_this_turn, incoming) { return dead; }
                        d.packets += 1;
                        if incoming {
                            t.rx = d;
                            t.received_this_turn += 1;
                        } else { t.tx = d; }
                    }
                    Event::NewTurn => t.received_this_turn = 0,
                    Event::Tick => {}
                    Event::Abort => return dead,
                }
                (t, true)
            }
        }
    };
}

// Test-only post-admission controller. No key material or public entry point.
include!("decision.rs");
macro_rules! executable { ($($i:item)*) => { $($i)* }; }
fixed_decisions!(executable);
#[cfg(feature = "private-tls")]
mod frame;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Flight {
    ClientShare = 1,
    ServerShare,
    ClientFinish,
    ServerFinish,
}
struct Handshake {
    client: bool,
    state: u8,
}
impl Handshake {
    fn admitted(client: bool) -> Self {
        Self { client, state: 0 }
    }

    // Completion of a local write or successful verification of a peer flight.
    // Never feed raw outer datagrams into this transition.
    fn complete(&mut self, sending: bool, flight: Flight, current: bool, valid: bool) {
        self.state = step(
            self.state,
            self.client,
            sending,
            flight as u8,
            current,
            valid,
        );
    }
    fn record(&mut self, current: bool, size: usize) -> bool {
        if permits(self.state, current, size) {
            return true;
        }
        self.abort();
        false
    }
    fn abort(&mut self) {
        self.state = 5;
    }
}

use Flight::*;
const FLIGHTS: [Flight; 4] = [ClientShare, ServerShare, ClientFinish, ServerFinish];

#[test]
fn each_role_requires_both_finishes() {
    for client in [false, true] {
        let mut h = Handshake::admitted(client);
        for (i, flight) in FLIGHTS.into_iter().enumerate() {
            assert!(!permits(h.state, true, 1));
            h.complete(client == (i % 2 == 0), flight, true, true);
        }
        assert!(h.record(true, 1) && h.record(true, 16384));
        assert!(!h.record(false, 1));
        assert!(!h.record(true, 1));
    }
}
#[test]
fn wrong_flight_direction_or_failed_check_is_terminal() {
    for client in [false, true] {
        for state in 0..=4 {
            for kind in 0..=u8::MAX {
                for sending in [false, true] {
                    for (current, valid) in
                        [(false, false), (false, true), (true, false), (true, true)]
                    {
                        let next = step(state, client, sending, kind, current, valid);
                        let expected = FLIGHTS.get(state as usize).map(|f| *f as u8);
                        if current
                            && valid
                            && expected == Some(kind)
                            && sending == (client == (state % 2 == 0))
                        {
                            assert_eq!(next, state + 1);
                        } else {
                            assert_eq!(next, 5);
                            assert_eq!(step(next, client, sending, kind, true, true), 5);
                        }
                    }
                }
            }
        }
    }
}
#[test]
fn invalid_records_and_abort_close_permanently() {
    for size in [0, 16385, usize::MAX] {
        let mut h = Handshake {
            client: true,
            state: 4,
        };
        assert!(!h.record(true, size));
        assert!(!h.record(true, 1));
    }
    for state in 0..=4 {
        let mut h = Handshake {
            client: false,
            state,
        };
        h.abort();
        h.complete(false, ClientShare, true, true);
        assert!(!h.record(true, 1));
    }
}

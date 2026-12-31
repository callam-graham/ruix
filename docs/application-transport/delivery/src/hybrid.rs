// Shared test-only frame, key schedule and state transitions. No ruix-connect adapter.
macro_rules! executable { ($($i:item)*) => { $($i)* }; }
include!("../../../../crates/connect/src/fixed/envelope.rs");
include!("../../../../crates/connect/src/fixed/schedule.rs");
include!("../../../../crates/connect/src/fixed/decision.rs");
fixed_decisions!(executable);

pub const COST: usize = HEADER + TAG;
const ID: [u8; 16] = [1; 16];

pub fn key(purpose: u8) -> [u8; 32] {
    let scope = Scope {
        server: [2; 16],
        service: "selah",
        epoch: 1,
        session: 1,
    };
    let mut out = [0; 32];
    scope.derive_into(&[7; 32], ID, purpose, &mut out);
    out
}

pub struct Lane {
    sender: Sender,
    receiver: Receiver,
    pub late: usize,
    pub rejected: usize,
    pub stale: usize,
    diagnostics: bool,
}
impl Lane {
    pub fn new(server: bool) -> Self {
        let channel = || Channel::new(&key(if server { 2 } else { 1 }), server, ID, 1, 1);
        Self {
            sender: Sender {
                channel: channel(),
                last: 0,
            },
            receiver: Receiver {
                channel: channel(),
                high: 0,
                slots: [0; 64],
            },
            late: 0,
            rejected: 0,
            stale: 0,
            diagnostics: std::env::var_os("ORDER_STATS").is_some(),
        }
    }
    pub fn seal(&mut self, raw: &[u8]) -> Vec<u8> {
        self.sender.seal(raw).unwrap()
    }
    pub fn open<'a>(&mut self, wire: &'a [u8]) -> Option<&'a [u8]> {
        let previous = self.receiver.high;
        let Some(raw) = self.receiver.open(wire, true) else {
            self.rejected += 1;
            // Diagnose a late authentic frame without changing admission.
            if self.diagnostics && bounded(wire.len()) {
                let (body, tag) = wire.split_at(wire.len() - TAG);
                let n = u64::from_be_bytes(body[34..HEADER].try_into().unwrap());
                if previous.saturating_sub(n) >= 64
                    && body[..34] == self.receiver.channel.prefix
                    && memcmp::eq(&self.receiver.channel.tag(body)?, tag)
                {
                    self.stale += 1;
                }
            }
            return None;
        };
        self.late += usize::from(previous == self.receiver.high);
        let server = self.receiver.channel.prefix[1] == 1;
        allowed(raw, server).then_some(raw)
    }
}

include!("flow.rs");
#[derive(Default)]
pub struct Controller([u8; 2]);
impl Controller {
    pub fn flight(&mut self, kind: u8, from: usize) {
        for (i, state) in self.0.iter_mut().enumerate() {
            *state = step(*state, i == 0, i == from, kind, true, true);
            assert_eq!(*state, kind);
        }
    }
    pub fn confirmed(&self) {
        assert!(self.0.iter().all(|&s| permits(s, true, 16384)));
    }
    pub fn ack() -> &'static [u8] {
        ACK
    }
}

#[cfg(test)]
pub fn test_segment() -> [u8; 40] {
    let mut p = [0; 40];
    p[0] = 0x45;
    p[3] = 40;
    p[9] = 6;
    p[12..20].copy_from_slice(&[192, 0, 2, 1, 192, 0, 2, 2]);
    p[20..22].copy_from_slice(&5001u16.to_be_bytes());
    p[22..24].copy_from_slice(&5000u16.to_be_bytes());
    p[32] = 0x50;
    p
}

#[test]
fn scope_direction_and_replay() {
    let mut client = Lane::new(false);
    let mut server = Lane::new(true);
    let raw = test_segment();
    let wire = client.seal(&raw);
    assert!(server.open(&wire).is_none());
    assert_eq!(client.open(&wire), Some(raw.as_slice()));
    assert!(client.open(&wire).is_none());
    let reflected = server.seal(&raw);
    assert!(server.open(&reflected).is_none());
}

#[test]
fn diagnostics_do_not_admit_stale_frames() {
    let mut lane = Lane::new(false);
    lane.diagnostics = true;
    let raw = test_segment();
    let mut packets: Vec<_> = (0..65).map(|_| lane.seal(&raw)).collect();
    assert!(lane.open(&packets[64]).is_some());
    assert!(lane.open(&packets[0]).is_none());
    *packets[0].last_mut().unwrap() ^= 1;
    assert!(lane.open(&packets[0]).is_none());
    assert!(lane.open(&packets[1]).is_some());
    assert!(lane.open(&packets[1]).is_none());
    assert_eq!((lane.late, lane.rejected, lane.stale), (1, 3, 1));
}

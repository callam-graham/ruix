//! Timers for one authenticated control and the stream producer's shutdown.
//! Supply monotonic timestamps. Discard the session on Abort or send failure.
use crate::policy::{retry_control, shutdown};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub enum Attempt {
    Wait,
    Send,
    Abort,
}

pub struct Retries {
    started: Instant,
    due: Instant,
    attempts: u8,
    cancel: bool,
}
impl Retries {
    pub fn new(now: Instant, cancel: bool) -> Self {
        Self {
            started: now,
            due: now,
            attempts: 0,
            cancel,
        }
    }
    /// A Send consumes an attempt. Allow a full reply interval after the last one.
    pub fn poll(&mut self, now: Instant) -> Attempt {
        let Some(age) = now.checked_duration_since(self.started) else {
            return Attempt::Abort;
        };
        if age >= Duration::from_secs(5) {
            return Attempt::Abort;
        }
        if now < self.due {
            return Attempt::Wait;
        }
        if !retry_control(self.attempts, age.as_millis() as u64) {
            return Attempt::Abort;
        }
        let delay = if self.cancel {
            (60u64 << self.attempts).min(250)
        } else {
            250
        };
        self.attempts += 1;
        self.due = now + Duration::from_millis(delay);
        Attempt::Send
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Open,
    Closing(Instant),
    Linger(Instant),
    Retired,
    Aborted,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Stream,
    Close,
    Retry,
    Linger,
    Retire,
    Abort,
}

#[derive(Default)]
pub struct Shutdown(Phase);
impl Shutdown {
    pub fn poll(&mut self, now: Instant, drained: bool) -> Action {
        let (closing, closed, start) = match self.0 {
            Phase::Open => (false, false, now),
            Phase::Closing(t) => (true, false, t),
            Phase::Linger(t) => (true, true, t),
            Phase::Retired => return Action::Retire,
            Phase::Aborted => return Action::Abort,
        };
        let elapsed = now
            .checked_duration_since(start)
            .map_or(u64::MAX, |d| d.as_millis().min(u64::MAX as u128) as u64);
        match shutdown(drained, closing, closed, elapsed) {
            0 => Action::Stream,
            1 => {
                self.0 = Phase::Closing(now);
                Action::Close
            }
            2 => Action::Retry,
            3 => Action::Linger,
            4 if now >= start => {
                self.0 = Phase::Retired;
                Action::Retire
            }
            _ => {
                self.0 = Phase::Aborted;
                Action::Abort
            }
        }
    }
    /// Check eligibility before opening or acknowledging a final control.
    /// A duplicate may be acknowledged during linger without resetting it.
    pub fn accepts_final(&mut self, now: Instant) -> bool {
        matches!(self.poll(now, false), Action::Retry | Action::Linger)
    }
    /// Call only after authenticating the first final control.
    pub fn confirmed(&mut self, now: Instant) -> bool {
        if self.poll(now, false) != Action::Retry {
            return false;
        }
        self.0 = Phase::Linger(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadlines_and_duplicate_final() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut s = Shutdown::default();
        assert!(!s.accepts_final(t));
        assert_eq!(s.poll(t, true), Action::Close);
        assert!(s.confirmed(at(4999)));
        assert!(s.accepts_final(at(6098)));
        assert!(!s.confirmed(at(6098)));
        assert!(!s.accepts_final(at(6099)));
        assert_eq!(s.poll(at(6100), true), Action::Retire);
        let mut s = Shutdown::default();
        assert_eq!(s.poll(t, true), Action::Close);
        assert!(!s.confirmed(at(5000)));
        assert_eq!(s.poll(at(5001), true), Action::Abort);
    }
    #[test]
    fn control_budget() {
        let t = Instant::now();
        for (cancel, times) in [
            (false, [0, 250, 500, 750, 1000]),
            (true, [0, 60, 180, 420, 670]),
        ] {
            let mut r = Retries::new(t, cancel);
            for (i, ms) in times.into_iter().enumerate() {
                let now = t + Duration::from_millis(ms);
                if i > 0 {
                    assert_eq!(r.poll(now - Duration::from_millis(1)), Attempt::Wait);
                }
                assert_eq!(
                    r.poll(now),
                    if i == 4 {
                        Attempt::Abort
                    } else {
                        Attempt::Send
                    }
                );
            }
            let mut r = Retries::new(t, cancel);
            assert_eq!(r.poll(t + Duration::from_millis(4999)), Attempt::Send);
            assert_eq!(r.poll(t + Duration::from_millis(5000)), Attempt::Abort);
        }
    }
}

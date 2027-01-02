//! Experimental one-way ordered delivery. The caller authenticates every
//! packet before passing data or ACKs here and rewraps each retransmission.
//! No sockets, cryptography, enrollment or persistent state.
#![forbid(unsafe_code)]
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
/// Low-level predicates shared with Verus. Callers must honor the bounds
/// specified in policy.rs. Most integrations only need Sender and Receiver.
pub mod policy {
    include!("policy.rs");
    macro_rules! execute {
        ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
           [$($pre:tt)*] [$($post:tt)*] $body:block)*) => {
            $(pub fn $name($($arg:$ty),*) -> $ret $body)*
        };
    }
    ordered_policy!(execute);
}
use policy::*;
pub mod lifecycle;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidWindow,
    InvalidLength,
    WindowFull,
    RetryLimit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// Legacy cut on each retry.
    Head,
    /// Only retry the oldest missing frame, with one cut per flight.
    Flight,
    /// Also repair later gaps with selective ACK evidence.
    Selective,
}
/// Out-of-order storage for one authenticated stream direction.
pub struct Receiver {
    base: u64,
    slots: [Option<(u64, Vec<u8>)>; 64],
}
impl Default for Receiver {
    fn default() -> Self {
        Self {
            base: 0,
            slots: std::array::from_fn(|_| None),
        }
    }
}
impl Receiver {
    pub fn base(&self) -> u64 {
        self.base
    }
    /// Emit contiguous payloads once and return the selective bitmap relative
    /// to the updated base. Bit zero (the first gap) is always clear.
    pub fn data(&mut self, n: u64, data: &[u8], mut emit: impl FnMut(&[u8])) -> u64 {
        self.try_data(n, data, |chunk| {
            emit(chunk);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap()
    }
    /// Stop at the first rejected chunk. On error discard the receiver
    /// and session without acknowledging the rejected delivery.
    pub fn try_data<E>(
        &mut self,
        n: u64,
        data: &[u8],
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<u64, E> {
        let slot = &mut self.slots[ring_index(n)];
        if buffer(
            self.base,
            n,
            64,
            slot.is_none(),
            (1..=1117).contains(&data.len()),
        ) {
            *slot = Some((n, data.to_vec()));
        }
        loop {
            let slot = &mut self.slots[ring_index(self.base)];
            let next = release(self.base, slot.as_ref().map(|(tag, _)| *tag));
            if next == self.base {
                break;
            }
            let (_, chunk) = slot.take().expect("release requires a matching tag");
            emit(&chunk)?;
            self.base = next;
        }
        let mut mask = 0;
        for i in 1..64 {
            let tag = self.slots[ring_index(self.base + i)]
                .as_ref()
                .map(|(tag, _)| *tag);
            if report_slot(self.base, i, tag) {
                mask |= 1 << i;
            }
        }
        Ok(mask)
    }
}

struct Flight {
    bytes: Box<[u8]>,
    sent: Instant,
    retries: u32,
    received: bool,
}
#[derive(Default)]
struct Timer {
    mean: f64,
    variation: f64,
}
impl Timer {
    fn sample(&mut self, d: Duration) {
        let x = d.as_secs_f64();
        if self.mean == 0. {
            self.mean = x;
            self.variation = x / 2.;
        } else {
            self.variation = 0.75 * self.variation + 0.25 * (self.mean - x).abs();
            self.mean = 0.875 * self.mean + 0.125 * x;
        }
    }
    fn delay(&self, retries: u32) -> Duration {
        let t = if self.mean == 0. {
            1.
        } else {
            (self.mean + 4. * self.variation).max(0.2)
        };
        Duration::from_secs_f64((t * 2_f64.powi(retries as i32)).min(3.2))
    }
}
/// An immutable frame to resend inside a fresh authenticated envelope.
#[derive(Debug, PartialEq, Eq)]
pub struct Retry<'a> {
    pub index: u64,
    pub bytes: &'a [u8],
    pub fast: bool,
}

/// Bounded transmission queue for one stream. Discard on terminal error.
pub struct Sender {
    base: u64,
    window: u64,
    cap: u64,
    recovery_end: u64,
    queue: VecDeque<Flight>,
    timer: Timer,
}
impl Sender {
    pub fn new(window: u64, cap: u64) -> Result<Self, Error> {
        if window == 0 || window > cap || cap > 64 {
            return Err(Error::InvalidWindow);
        }
        Ok(Self {
            base: 0,
            window,
            cap,
            recovery_end: 0,
            queue: VecDeque::new(),
            timer: Timer::default(),
        })
    }
    pub fn base(&self) -> u64 {
        self.base
    }
    pub fn window(&self) -> u64 {
        self.window
    }
    pub fn set_window(&mut self, w: u64) {
        self.window = w.clamp(1, self.cap);
    }
    /// Smoothed round-trip time in seconds, zero until the first sample.
    pub fn rtt(&self) -> f64 {
        self.timer.mean
    }
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
    pub fn can_send(&self) -> bool {
        issue(self.base, self.next(), self.window) > self.next()
    }
    /// Queue one immutable frame before sending it. Number it with next().
    pub fn enqueue(&mut self, bytes: Vec<u8>) -> Result<&[u8], Error> {
        if bytes.is_empty() || bytes.len() > 1126 {
            return Err(Error::InvalidLength);
        }
        if !self.can_send() {
            return Err(Error::WindowFull);
        }
        self.queue.push_back(Flight {
            bytes: bytes.into_boxed_slice(),
            sent: Instant::now(),
            retries: 0,
            received: false,
        });
        Ok(&self.queue.back().unwrap().bytes)
    }

    pub fn next(&self) -> u64 {
        self.base + self.queue.len() as u64
    }
    /// Authenticate before calling. Discard impossible ranges and merge
    /// selective evidence monotonically while waiting for cumulative receipt.
    pub fn ack(&mut self, n: u64, mask: u64) {
        if mask & 1 != 0
            || !valid_ack(
                self.base,
                self.next(),
                n,
                (64 - mask.leading_zeros()).into(),
            )
        {
            return;
        }
        // A cumulative ACK names the first missing chunk. Moving the
        // head onto a selectively received chunk would disable its timer.
        // Range validation above bounds this offset to 0..=64.
        if self
            .queue
            .get((n - self.base) as usize)
            .is_some_and(|f| f.received)
        {
            return;
        }
        let advanced = n > self.base;
        while self.base < n {
            let f = self.queue.pop_front().unwrap();
            if self.base + 1 == n && !f.received && f.retries == 0 {
                self.timer.sample(f.sent.elapsed());
            }
            self.base += 1;
        }
        if advanced {
            self.window = resize(self.window, false).min(self.cap);
        }
        for (i, f) in self.queue.iter_mut().enumerate() {
            f.received |= mask & (1 << i) != 0;
        }
    }

    /// Return at most one retry per call. The caller supplies pacing.
    /// RetryLimit is terminal for the stream.
    pub fn retry(&mut self, mode: Recovery) -> Result<Option<Retry<'_>>, Error> {
        self.retry_after(mode, Duration::ZERO)
    }

    /// Require a minimum age for selective evidence. Head timeouts take
    /// precedence even if the requested delay exceeds the timer.
    pub fn retry_after(
        &mut self,
        mode: Recovery,
        min_age: Duration,
    ) -> Result<Option<Retry<'_>>, Error> {
        let mut later = 0;
        let mut candidate = None;
        for (i, f) in self.queue.iter().enumerate().rev() {
            if f.received {
                later += 1;
                continue;
            }
            let expired = i == 0 && f.sent.elapsed() >= self.timer.delay(f.retries);
            if !expired && f.sent.elapsed() < min_age {
                continue;
            }
            if repair(
                i as u64,
                later,
                f.received,
                f.retries,
                expired,
                mode == Recovery::Selective,
            ) {
                candidate = Some((i, !expired && later >= 3 && f.retries == 0));
            }
        }
        let Some((i, fast)) = candidate else {
            return Ok(None);
        };
        let n = self.base + i as u64;
        let repeated = self.queue[i].retries > 0;
        if self.queue[i].retries >= 5 {
            return Err(Error::RetryLimit);
        }
        if mode == Recovery::Head {
            self.window = resize(self.window, true);
        } else {
            self.window = loss_window(self.window, n, self.recovery_end, repeated);
            if n >= self.recovery_end || repeated {
                self.recovery_end = self.next();
            }
        }
        let f = &mut self.queue[i];
        f.sent = Instant::now();
        f.retries += 1;
        Ok(Some(Retry {
            index: n,
            bytes: &f.bytes,
            fast,
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selective_delivery() {
        let mut rx = Receiver::default();
        let mut bytes = Vec::new();
        for (n, v, mask) in [(64, 9, 0), (1, 2, 2), (1, 3, 2), (0, 1, 0), (0, 4, 0)] {
            assert_eq!(rx.data(n, &[v], |p| bytes.extend_from_slice(p)), mask);
        }
        assert_eq!(bytes, [1, 2]);
        let mut tx = Sender {
            base: 0,
            recovery_end: 0,
            window: 8,
            cap: 8,
            queue: (0..4)
                .map(|i| Flight {
                    bytes: vec![i].into(),
                    sent: Instant::now(),
                    received: false,
                    retries: 0,
                })
                .collect(),
            timer: Timer::default(),
        };
        for (n, m) in [(1, 1), (1, 8), (5, 0), (u64::MAX, 0)] {
            tx.ack(n, m);
        }
        assert_eq!(tx.base, 0);
        tx.ack(0, 14);
        assert_eq!(tx.retry(Recovery::Head).unwrap().unwrap().bytes, &[0]);
        assert_eq!(tx.retry(Recovery::Head).unwrap(), None);
        tx.ack(4, 0);
        assert_eq!(tx.timer.mean, 0.);
        tx.timer.sample(Duration::from_millis(20));
        assert_eq!(tx.timer.delay(0), Duration::from_millis(200));
        assert_eq!(tx.timer.delay(5), Duration::from_millis(3200));
    }

    #[test]
    fn lost_ack_and_retry_limit() {
        let mut tx = Sender {
            base: 0,
            recovery_end: 0,
            window: 32,
            cap: 32,
            timer: Timer::default(),
            queue: VecDeque::from([Flight {
                bytes: vec![42].into(),
                sent: Instant::now(),
                received: false,
                retries: 0,
            }]),
        };
        let mut rx = Receiver::default();
        let mut delivered = Vec::new();
        for _ in 0..5 {
            tx.queue[0].sent = Instant::now() - Duration::from_secs(4);
            let chunk = tx.retry(Recovery::Head).unwrap().unwrap();
            assert_eq!(
                rx.data(0, chunk.bytes, |bytes| delivered.extend_from_slice(bytes)),
                0
            );
            assert_eq!(rx.base, 1);
        }
        assert_eq!(delivered, [42]);
        tx.queue[0].sent = Instant::now() - Duration::from_secs(4);
        assert!(tx.retry(Recovery::Head).is_err());
        assert_eq!(tx.window, 1);
    }

    #[test]
    fn delivery_error_stops_buffered_release() {
        let mut rx = Receiver::default();
        rx.data(1, &[1], |_| panic!());
        let mut calls = 0;
        assert_eq!(
            rx.try_data(0, &[0], |_| {
                calls += 1;
                Err(())
            }),
            Err(())
        );
        assert_eq!((calls, rx.base()), (1, 0));
    }

    #[test]
    fn age_threshold_never_blocks_expired_head() {
        let mut tx = Sender::new(8, 8).unwrap();
        for i in 0..4 {
            tx.enqueue(vec![i]).unwrap();
        }
        tx.ack(0, 14);
        assert!(
            tx.retry_after(Recovery::Selective, Duration::MAX)
                .unwrap()
                .is_none()
        );
        tx.queue[0].sent = Instant::now() - Duration::from_secs(4);
        let r = tx
            .retry_after(Recovery::Selective, Duration::MAX)
            .unwrap()
            .unwrap();
        assert!(!r.fast);
        assert_eq!(r.index, 0);
    }

    #[test]
    fn stale_ring_entries_are_neither_emitted_nor_acknowledged() {
        let mut rx = Receiver {
            base: 64,
            ..Receiver::default()
        };
        rx.slots[0] = Some((0, vec![0]));
        rx.slots[1] = Some((1, vec![1]));
        assert_eq!(rx.data(66, &[66], |_| panic!("stale release")), 4);
        assert_eq!(rx.base(), 64);
    }

    #[test]
    fn sequence_limit_cannot_wrap() {
        let mut rx = Receiver {
            base: (1 << 32) - 1,
            ..Receiver::default()
        };
        let mut got = vec![];
        rx.data(1 << 32, &[2], |_| panic!());
        rx.data((1 << 32) - 1, &[1], |bytes| got.extend_from_slice(bytes));
        assert_eq!(got, [1]);
        assert_eq!(rx.base(), 1 << 32);
        assert_eq!(rx.data(0, &[3], |_| panic!()), 0);
    }

    #[test]
    fn high_bit_and_ring_wrap() {
        let mut rx = Receiver::default();
        assert_eq!(rx.data(63, &[63], |_| panic!()), 1 << 63);
        let mut got = Vec::new();
        for n in (0..128).filter(|n| *n != 63) {
            rx.data(n, &[n as u8], |bytes| got.extend_from_slice(bytes));
        }
        assert_eq!(got, (0..128).collect::<Vec<u8>>());
    }
}

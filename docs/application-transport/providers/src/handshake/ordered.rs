// Deterministic event simulation. No sockets, packet encoding or credentials.
pub(super) use ruix_transport::policy::*;
#[derive(Default)]
struct Receiver {
    base: u64,
    slots: [Option<u64>; 8],
}
impl Receiver {
    fn receive(&mut self, n: u64, valid: bool, mut deliver: impl FnMut(u64)) {
        let slot = &mut self.slots[(n % 8) as usize];
        if !buffer(self.base, n, 8, slot.is_none(), valid) {
            return;
        }
        *slot = Some(n);
        loop {
            let head = &mut self.slots[(self.base % 8) as usize];
            let next = release(self.base, *head);
            if next == self.base {
                break;
            }
            deliver(head.take().unwrap());
            self.base = next;
        }
    }
}

#[derive(Clone, Copy)]
enum Event {
    Data(u64),
    Ack(u64),
}
fn simulate(seed: u64, blackhole: bool) -> (bool, u64, u64) {
    // Reproducible jitter, erasures and duplicates in both directions.
    let mut state = seed;
    let mut draw = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        state >> 32
    };
    let mut pending = std::collections::BTreeMap::<u64, Vec<Event>>::new();
    let mut receiver = Receiver::default();
    let (mut base, mut next, mut window) = (0, 0, 4);
    let (mut retries, mut deadline, mut repeats, mut delivered) = (0, 0, 0, 0);
    const TOTAL: u64 = 128;
    for now in 0..120_000 {
        let events = pending.remove(&now).unwrap_or_default();
        let mut emit = |event| {
            if blackhole || draw() % 16 == 0 {
                return;
            }
            pending
                .entry(now + 10 + draw() % 21)
                .or_default()
                .push(event);
            if draw() % 5 == 0 {
                pending.entry(now + 50).or_default().push(event);
            }
        };
        for event in events {
            match event {
                Event::Data(n) => {
                    receiver.receive(n, true, |seq| {
                        assert_eq!(seq, delivered);
                        delivered += 1;
                    });
                    // Repeat cumulative ACK even for already released data.
                    emit(Event::Ack(receiver.base));
                }
                Event::Ack(n) => {
                    let advanced = acknowledge(base, next, n, true);
                    if advanced > base {
                        base = advanced;
                        window = resize(window, false).min(8);
                        retries = 0;
                        deadline = now + timeout(0).unwrap();
                    }
                }
            }
        }
        if base == TOTAL {
            return (true, delivered, repeats);
        }
        if base < next && now >= deadline {
            let Some(wait) = timeout(retries + 1) else {
                return (false, delivered, repeats);
            };
            retries += 1;
            repeats += 1;
            emit(Event::Data(base));
            window = resize(window, true);
            deadline = now + wait;
        } else if next < TOTAL && issue(base, next, window) > next {
            if base == next {
                deadline = now + timeout(0).unwrap();
            }
            emit(Event::Data(next));
            next += 1;
        }
        assert!(base <= delivered && delivered <= next && next - base <= 8);
    }
    panic!("simulation deadline exceeded")
}

#[test]
fn loss_duplication_and_reordering() {
    for seed in 1..=64 {
        let (ok, delivered, repeats) = simulate(seed, false);
        assert!(ok && delivered == 128 && repeats > 0, "seed {seed}");
    }
    assert_eq!(simulate(1, true), (false, 0, 4));
}
#[test]
fn rejected_inputs_and_exhaustion() {
    assert_eq!(control_action(true, true, true), 2);
    assert!(!retry_control(4, 0));
    assert!(!retry_control(0, 5000));
    assert_eq!(congested(64), 56);
    assert_eq!(pace(64, 20000), 312);
    assert!(valid_ack(0, 32, 0, 32));
    assert!(!valid_ack(0, 32, 1, 32));
    assert_eq!(acknowledge(3, 5, 6, true), 3);
    assert_eq!(acknowledge(3, 5, 4, false), 3);
    assert_eq!(issue(1 << 32, 1 << 32, 8), 1 << 32);
    let mut rx = Receiver::default();
    for (n, valid) in [
        (8, true),
        (0, false),
        (u64::MAX, true),
        (1, true),
        (1, true),
    ] {
        rx.receive(n, valid, |_| panic!("premature delivery"));
    }
    let mut got = Vec::new();
    for n in [0, 1, 0] {
        rx.receive(n, true, |x| got.push(x));
    }
    assert_eq!(got, [0, 1]);
}

#[test]
fn sustained_pressure_reopens_capacity_and_close_is_terminal() {
    assert_eq!(loss_window(64, 2, 0, false), 32);
    assert_eq!(loss_window(32, 3, 66, false), 32);
    assert_eq!(loss_window(32, 3, 66, true), 16);
    let mut w = 64;
    for _ in 0..40 {
        w = adapt(w, true, true, false);
    }
    assert_eq!(w, 1);
    assert_eq!(adapt(w, true, false, true), 1);
    for _ in 0..32 {
        w = adapt(w, true, false, false);
    }
    assert_eq!(w, 64);
    assert_eq!(shutdown(false, false, false, 0), 0);
    assert_eq!(shutdown(true, false, false, 0), 1);
    assert_eq!(shutdown(true, true, false, 4999), 2);
    assert_eq!(shutdown(true, true, false, 5000), 5);
    assert_eq!(shutdown(true, true, true, 1099), 3);
    assert_eq!(shutdown(true, true, true, 1100), 4);
}

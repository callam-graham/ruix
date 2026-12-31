// ruix regression for RUSTSEC-2026-0255.
use sized_chunks::{Chunk, InlineArray};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

struct Item<'a>(&'a Cell<u8>, bool);
impl Drop for Item<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
        if self.1 && self.0.get() == 1 {
            panic!("test destructor");
        }
    }
}

#[test]
fn each_element_is_retired_once() {
    macro_rules! check {
        ($container:expr, $push:ident, $op:ident($($arg:expr),*)) => {{
            let counts = [Cell::new(0), Cell::new(0), Cell::new(0)];
            let mut items = $container;
            for (i, count) in counts.iter().enumerate() {
                items.$push(Item(count, i == 1));
            }
            assert!(catch_unwind(AssertUnwindSafe(|| items.$op($($arg),*))).is_err());
            drop(items);
            assert_eq!(counts.map(Cell::into_inner), [1, 1, 1]);
        }};
    }
    check!(Chunk::<Item>::new(), push_back, clear());
    check!(Chunk::<Item>::new(), push_back, drop_left(2));
    check!(Chunk::<Item>::new(), push_back, drop_right(1));
    check!(InlineArray::<Item, [usize; 16]>::new(), push, clear());
    #[cfg(feature = "ringbuffer")]
    {
        use sized_chunks::RingBuffer;
        check!(RingBuffer::<Item>::new(), push_back, clear());
        check!(RingBuffer::<Item>::new(), push_back, drop_left(2));
        check!(RingBuffer::<Item>::new(), push_back, drop_right(1));
    }
}

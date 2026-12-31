// Shared executable predicates for the lab and Verus.
macro_rules! decisions {
    ($emit:ident) => {
        $emit! {
            fn open(ok: bool, active: bool, epoch: u64, offered: u64, floor: u64, session: u64) -> bool {
                ok && active && offered == epoch && session > floor
            }
            fn fresh(ok: bool, high: u64, seen: u64, n: u64) -> bool {
                if !ok || n == 0 || n <= seen {
                    return false;
                }
                n > high || high - n < 64
            }
        }
    };
}

use vstd::prelude::*;
include!("../src/draft/limits.rs");
macro_rules! verify {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:bool)
       [$($contract:tt)*] $body:block)*) => {
        verus! {
            $(fn $name($($arg:$ty),*) -> ($out:bool)
                ensures $($contract)*,
            $body)*
            fn irreversible_deadline(now:u64, later:u64, seen:u64, progress:u64, live:bool,
                                     closing:bool, since:u64) -> (ok:bool)
                requires progress <= seen <= now <= later, since <= seen,
                ensures !ok,
            {
                !timely(now,seen,progress,live,closing,since)
                    && timely(later,seen,progress,live,closing,since)
            }
            // Exercise the exact evaluation order of the record charge.
            fn charge(seq:u64, used:u64, len:u64, close:bool, queued:u64, held:u64)
                -> (totals:Option<(u64,u64,u64,u64)>)
                ensures
                    totals.is_some() ==> ({
                        let t = totals.unwrap();
                        t.0 == seq + 1 && t.0 <= 1048576
                        && t.1 == used + len && t.1 <= 8589934592
                        && t.2 == queued + 1 && t.2 <= 8
                        && t.3 == held + len + 27 && t.3 <= 1048576
                    }),
            {
                if fits(seq, used, len, close) && room(queued, held, len + 27) {
                    Some((seq + 1, used + len, queued + 1, held + len + 27))
                } else { None }
            }
            fn close_reserved(seq:u64, used:u64, len:u64) -> (safe:bool)
                ensures safe,
            {
                !fits(seq,used,len,false) || fits(seq+1,used+len,0,true)
            }
        }
    };
}
draft_limits!(verify);
fn main() {}

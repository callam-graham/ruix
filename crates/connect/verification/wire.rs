use vstd::prelude::*;
include!("../src/draft/wire/codec.rs");
macro_rules! verify {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$result:ty)
       [$($contract:tt)*] $body:block)*) => {
        verus! {
            $(fn $name($($arg:$ty),*) -> ($out:$result)
                ensures $($contract)*,
            $body)*
            fn sequence_round_trip(seq:u64) -> (n:u64)
                ensures n == seq,
            { parse_counter(counter(seq)) }
            fn canonical(bytes:[u8;3]) -> (ok:bool)
                ensures ok,
            {
                if let Some((kind,n)) = parse_prefix(bytes) {
                    let b = prefix(kind,n).unwrap();
                    b[0] == bytes[0] && b[1] == bytes[1] && b[2] == bytes[2]
                } else { true }
            }
            fn round_trip(k:u8, n:usize) -> (ok:bool)
                ensures ok == ((k == 1 && n == 1248) || (k == 2 && n == 1152)
                || ((k == 3 || k == 4) && n == 32)
                || (k == 5 && 1 <= n <= 16384) || (k == 6 && n == 0)),
            {
                if let Some(bytes) = prefix(k,n) {
                    let parsed = parse_prefix(bytes).unwrap();
                    parsed.0 == k && parsed.1 == n
                } else { false }
            }
        }
    };
}
codec!(verify);
fn main() {}

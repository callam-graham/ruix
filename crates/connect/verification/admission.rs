use vstd::prelude::*;
include!("../src/private_tls/decision.rs");

macro_rules! verified {
    (fn $name:ident($ok:ident: bool, $last:ident: u64, $n:ident: u64, $size:ident: usize) -> u64 $body:block) => {
        verus! {
            fn $name($ok: bool, $last: u64, $n: u64, $size: usize) -> (next: u64)
                ensures
                    next >= $last,
                    (next > $last) <==> ($ok && 1 <= $size <= 4096 && $n > $last),
                    next > $last ==> next == $n,
                    $n <= $last ==> next == $last,
            $body
        }
    };
}
admission!(verified);
fn main() {}

use vstd::prelude::*;
include!("../src/fixed/window.rs");
macro_rules! verified {
    (fn $size:ident($len:ident:usize)->bool $one:block
     fn $accept:ident($a:ident:bool,$b:ident:bool,$h:ident:u64,$s:ident:u64,$n:ident:u64)->bool $two:block) => {
        verus! {
            fn $size($len:usize)->(ok:bool)
                ensures ok <==> (1 <= $len - 42 - 32 <= 1126),
            $one
            fn $accept($a:bool,$b:bool,$h:u64,$s:u64,$n:u64)->(ok:bool)
                ensures ok <==> ($a && $b && $s < $n && $n + 64 > $h),
            $two
            fn duplicate(high:u64,n:u64)->(admitted:bool)
                ensures !admitted,
            { accept(true,true,high,n,n) }

            proof fn different_slots(x:u64,y:u64)
                requires x < y, y - x < 64,
                ensures x % 64 != y % 64,
            {
                assert(x as int == 64 * (x as int / 64) + (x as int % 64)) by(nonlinear_arith);
                assert(y as int == 64 * (y as int / 64) + (y as int % 64)) by(nonlinear_arith);
            }
        }
    }
}
frame_decisions!(verified);
fn main() {}

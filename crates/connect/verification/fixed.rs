use vstd::prelude::*;
include!("../src/fixed/decision.rs");
macro_rules! verified {
    (fn $step:ident($s:ident:u8,$c:ident:bool,$out:ident:bool,$k:ident:u8,$live:ident:bool,$ok:ident:bool)->u8 $body:block
     fn $permit:ident($p:ident:u8,$cur:ident:bool,$n:ident:usize)->bool $check:block) => {
        verus! {
            fn $step($s:u8,$c:bool,$out:bool,$k:u8,$live:bool,$ok:bool)->(next:u8)
                ensures
                    next == 5 || (next == $s + 1 && next <= 4),
                    next != 5 <==> ($s < 4 && $live && $ok && $k == $s + 1
                        && ($out == ($c == ($s == 0 || $s == 2)))),
                    next == 4 ==> $s == 3 && $k == 4 && $live && $ok && $out != $c,
                    $s == 5 ==> next == 5,
            $body
            fn $permit($p:u8,$cur:bool,$n:usize)->(allow:bool)
                ensures allow <==> ($p == 4 && $cur && 1 <= $n <= 16384),
            $check
            fn late_after_failure(s:u8,c:bool,out:bool,k:u8,n:usize)->(allowed:bool)
                ensures !allowed,
            {
                let failed=step(s,c,out,k,true,false);
                permits(step(failed,c,out,k,true,true),true,n)
            }
        }
    };
}
fixed_decisions!(verified);
fn main() {}

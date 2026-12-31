use vstd::prelude::*;
include!("../src/policy.rs");
macro_rules! verify_policy {
    (fn $a:ident($s:ident:u8,$ad:ident:bool,$c:ident:bool,$r:ident:bool)->u8 $one:block
     fn $b:ident($state:ident:u8,$q:ident:usize,$n:ident:usize)->bool $two:block) => {
        verus! {
            fn $a($s:u8,$ad:bool,$c:bool,$r:bool)->(next:u8)
                ensures
                    next <= 3,
                    $r || $s >= 3 ==> next == 3,
                    (next == 1 && $s == 0) ==> $ad,
                    next == 2 ==> !$r && ($s == 2 || ($s == 1 && $c)),
                    $s == 0 && !$ad && !$r ==> next == 0,
                    $s == 0 && $ad && !$r ==> next == 1,
                    $s == 1 && $c && !$r ==> next == 2,
            $one
            fn $b($state:u8,$q:usize,$n:usize)->(ok:bool)
                ensures ok <==> ($state == 2 && $n > 0 && $q + $n <= 128),
            $two
            fn after_revoke(s:u8, q:usize, n:usize, admitted:bool, confirmed:bool)->(allowed:bool)
                ensures !allowed,
            {
                let closed=transition(s,false,false,true);
                let later=transition(closed,admitted,confirmed,false);
                enqueue(later,q,n)
            }
        }
    }
}
policy!(verify_policy);
fn main() {}

include!("../src/binding.rs");
macro_rules! verify_binding {
    (fn $a:ident($active:ident:bool,$e:ident:bool,$s:ident:bool,$fresh:ident:bool)->bool $one:block
     fn $b:ident($epoch:ident:u64,$other:ident:u64,$floor:ident:u64,$old:ident:u64,$on:ident:bool,$off:ident:bool)->bool $two:block) => {
        verus! {
            fn $a($active:bool,$e:bool,$s:bool,$fresh:bool)->(admit:bool)
                ensures admit <==> ($active && $e && $s && $fresh),
            $one
            fn $b($epoch:u64,$other:u64,$floor:u64,$old:u64,$on:bool,$off:bool)->(ok:bool)
                ensures ok <==> ($epoch==$other && $floor==$old && $on==$off),
                        $old < $floor || $other < $epoch || (!$on && $off) ==> !ok,
            $two
        }
    }
}
binding!(verify_binding);

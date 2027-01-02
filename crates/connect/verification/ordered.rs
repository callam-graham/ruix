use vstd::prelude::*;
include!("../../../docs/application-transport/providers/transport/src/policy.rs");
macro_rules! checked {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($pre:tt)*] [$($post:tt)*] $body:block)*) => {
        verus! {
            $(fn $name($($arg:$ty),*) -> ($out:$ret)
                requires $($pre)*,
                ensures $($post)*,
            $body)*
        }
    };
}
ordered_policy!(checked);
verus! {
    fn no_repeat_fast(index:u64,later:u64,retries:u32)->(ok:bool)
        requires retries>0,
        ensures !ok,
    {
        repair(index,later,false,retries,false,true)
    }

    fn no_repair_after_receipt(index:u64,later:u64,expired:bool)->(ok:bool)
        ensures !ok,
    {
        repair(index,later,true,0,expired,true)
    }

    fn later_gap(index:u64,later:u64)->(ok:bool)
        requires index>0,
        ensures ok <==> later>=3,
    {
        repair(index,later,false,0,true,true)
    }

    fn bounded_after_loss(w:u64,high:bool,rising:bool,rounds:u8)->(out:u64)
        requires 1<=w<=64,rounds>0,
        ensures 1<=out<=64,out<=w+1,high && rising ==> out<=w,
    {
        limit_growth(w,adapt(w,high,rising,false),rounds)
    }

    fn stable_after_rise(w:u64)->(out:u64)
        requires 1<=w<=64,
        ensures 1<out<=64,
    {
        let reduced=adapt(w,true,true,false);
        adapt(reduced,true,false,false)
    }

    fn one_cut(w:u64,n:u64,end:u64)->(out:u64)
        requires 2<=w<=64, n<end,
        ensures out==w/2,
    {
        let reduced=loss_window(w,n,n,false);
        loss_window(reduced,n,end,false)
    }

    fn no_reopen(drained:bool,closing:bool,elapsed:u64)->(action:u8)
        ensures action!=1, action!=2,
    {
        shutdown(drained,closing,true,elapsed)
    }

    fn retirement_persists(t:u64,later:u64)->(action:u8)
        requires t>=1100, later>=t,
        ensures action==4,
    {
        shutdown(false,true,true,later)
    }

    fn after_delivery(matching:bool,expected:bool)->(action:u8)
        ensures action!=1, (action==2) <==> matching,
    {
        control_action(matching,true,expected)
    }

    fn later_retry(n:u8,m:u8,t:u64,u:u64)->(ok:bool)
        requires n<=m,t<=u,
        ensures !ok,
    {
        !retry_control(n,t) && retry_control(m,u)
    }

    fn once(base:u64,n:u64)->(r:u64)
        requires base<=4294967296,
        ensures r<=base+1,
    {
        let next=release(base,Some(n));
        release(next,Some(n))
    }

    proof fn unique_slot(a:u64,b:u64)
        requires a<b<a+8,
        ensures a%8!=b%8,
    {
        assert(a as int==8*(a as int/8)+(a as int%8)) by(nonlinear_arith);
        assert(b as int==8*(b as int/8)+(b as int%8)) by(nonlinear_arith);
    }
    proof fn unique_wide_slot(a:u64,b:u64)
        requires a<b<a+32,
        ensures a%32!=b%32,
    {
        assert(a as int==32*(a as int/32)+(a as int%32)) by(nonlinear_arith);
        assert(b as int==32*(b as int/32)+(b as int%32)) by(nonlinear_arith);
    }
    proof fn unique_full_slot(a:u64,b:u64)
        requires a<b<a+64,
        ensures a%64!=b%64,
    {
        assert(a as int==64*(a as int/64)+(a as int%64)) by(nonlinear_arith);
        assert(b as int==64*(b as int/64)+(b as int%64)) by(nonlinear_arith);
    }
}
fn main() {}

verus! {
    fn distinct_live_slots(base:u64, n:u64, m:u64)
        requires base<=n<m, m<base+64,
    {
        let a=ring_index(n);
        let b=ring_index(m);
        assert(n%64 != m%64) by (nonlinear_arith)
            requires n<m, m<n+64;
        assert(a!=b);
    }

    fn stale_ring(base:u64, offset:u64, tag:u64)
        requires base<=4294967296, tag<base, 1<=offset<64,
    {
        let next=release(base,Some(tag));
        let reported=report_slot(base,offset,Some(tag));
        assert(next==base && !reported);
    }
}

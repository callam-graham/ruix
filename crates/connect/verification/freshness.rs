use vstd::prelude::*;
include!("../../../docs/application-transport/providers/src/handshake/freshness/policy.rs");
macro_rules! checked {
    (fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($post:tt)*] $body:block) => {
        verus! {
            fn $name($($arg:$ty),*) -> ($out:$ret)
                ensures $($post)*,
            $body
        }
    };
}
freshness_policy!(checked);
reservation_policy!(checked);
verus! {
    // IDs are abstract. The store must preserve every committed ID until
    // the generation changes. Replies require a successful durable write.
    spec fn accepted(spent:Set<int>,id:int,active:bool,generation:int,
                     presented:int,authenticated:bool,limit:nat,committed:bool)->bool {
        active && generation==presented && authenticated && committed
        && spent.len()<limit && !spent.contains(id)
    }

    proof fn replay(spent:Set<int>,later:Set<int>,id:int,g:int,limit:nat)
        requires spent.insert(id).subset_of(later),
        ensures !accepted(later,id,true,g,g,true,limit,true),
    {
        assert(spent.insert(id).contains(id));
    }

    proof fn denied(spent:Set<int>,id:int,g:int,limit:nat,new_generation:int)
        requires g<new_generation,
        ensures
            !accepted(spent,id,true,g,g,true,limit,false),
            !accepted(spent,id,false,g,g,true,limit,true),
            !accepted(Set::empty(),id,true,new_generation,g,true,limit,true),
    {}
}
fn main() {}

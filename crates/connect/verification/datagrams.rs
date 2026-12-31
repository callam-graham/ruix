include!("frame.rs");
include!("../../../docs/application-transport/providers/src/handshake/policy.rs");
macro_rules! checked {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($contract:tt)*] $body:block)*) => {
        verus! {
            $(fn $name($($arg:$ty),*) -> ($out:$ret)
                ensures $($contract)*,
            $body)*
        }
    };
}
datagram_policy!(checked);

verus! {
    fn repeated_packet(high:u64,seen:u64,n:u64) -> (again:bool)
        ensures !again,
    {
        let (_,h,s)=replay(true,true,high,seen,n);
        replay(true,true,h,s,n).0
    }

    fn budget_step(earned:u64,spent:u64,amount:u64) -> (out:Option<u64>)
        requires spent<=earned,
        ensures out.is_some() ==> spent+amount<=earned && out.unwrap()+spent+amount==earned,
    {
        credit(earned-spent,amount,true,false)
    }

    // Model independent persistence of the witness before the local rename.
    fn restart(old:u64,next:u64,witness_saved:bool,local_saved:bool) -> (floor:Option<u64>)
        requires old<next, local_saved ==> witness_saved,
        ensures floor.is_some() <==> (witness_saved==local_saved),
                floor.is_some() ==> floor.unwrap()==(if witness_saved {next}else{old}),
                witness_saved && floor.is_some() ==> floor.unwrap()>old,
    {
        recover(if local_saved {next}else{old},if witness_saved {next}else{old})
    }
}

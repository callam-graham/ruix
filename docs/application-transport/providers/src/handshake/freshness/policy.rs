// One authenticated pair for one grant generation. No eviction.
macro_rules! freshness_policy {
    ($emit:ident) => {
        $emit! {
            fn eligible(authenticated:bool,current:bool,seen:bool,used:usize,limit:usize)->(ok:bool)
            [ok <==> (authenticated && current && !seen && used<limit)]
            {
                authenticated && current && !seen && used<limit
            }
        }
    };
}

// Zero is refusal. The first admitted session has count one.
macro_rules! reservation_policy {
    ($emit:ident) => {
        $emit! {
            fn reserve_count(seen:bool,used:u64,limit:u64)->(next:u64)
            [(next == 0 <==> (seen || used >= limit))
              && (next > 0 ==> (next == used + 1 && next <= limit))]
            {
                if seen || used >= limit { 0 } else { used + 1 }
            }
        }
    };
}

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

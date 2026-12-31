// The caller supplies the last accepted number at slot n % 64.
macro_rules! frame_decisions {
    ($emit:ident) => {
        $emit! {
            fn bounded(size:usize)->bool {
                matches!(size, 75..=1200)
            }
            fn accept(auth:bool, bound:bool, high:u64, seen:u64, n:u64)->bool {
                auth && bound && n != 0 && n > seen && (n > high || high - n < 64)
            }
        }
    };
}

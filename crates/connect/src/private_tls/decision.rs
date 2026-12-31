// The verifier and the private experiment expand this same executable body.
// Return the new high-water mark. Only a strict increase admits the frame.
macro_rules! admission {
    ($emit:ident) => {
        $emit! {
            fn advance(authenticated: bool, last: u64, counter: u64, size: usize) -> u64 {
                if !authenticated || size == 0 || size > 4096 || counter <= last {
                    return last;
                }
                counter
            }
        }
    };
}

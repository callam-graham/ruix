// Single-owner lab connection. A terminal connection can never be reused.
macro_rules! policy {
    ($emit:ident) => {
        $emit! {
            fn transition(state: u8, admitted: bool, confirmed: bool, revoked: bool) -> u8 {
                if revoked || state >= 3 { return 3; }
                if state == 0 && admitted { return 1; }
                if state == 1 && confirmed { return 2; }
                state
            }
            fn enqueue(state: u8, queued: usize, added: usize) -> bool {
                state == 2 && added > 0 && queued <= 128 && added <= 128 - queued
            }
        }
    };
}

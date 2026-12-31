// Kept independent of packet parsing and storage for verification.
macro_rules! binding {
    ($emit:ident) => {
        $emit! {
            fn bound(active: bool, same_epoch: bool, same_session: bool, fresh_packet: bool) -> bool {
                active && same_epoch && same_session && fresh_packet
            }
            fn aligned(epoch:u64, other_epoch:u64, floor:u64, other_floor:u64, active:bool, other_active:bool) -> bool {
                epoch==other_epoch && floor==other_floor && active==other_active
            }
        }
    };
}

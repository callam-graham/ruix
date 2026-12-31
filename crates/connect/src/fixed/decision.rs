// States count completed events. 5 is terminal. The role fixes the direction.
macro_rules! fixed_decisions {
    ($emit:ident) => {
        $emit! {
            fn step(state:u8, client:bool, sending:bool, kind:u8, current:bool, valid:bool)->u8 {
                if !current || !valid || state >= 4 || kind != state + 1 {
                    return 5;
                }
                let client_sends = state == 0 || state == 2;
                if sending != (client == client_sends) {
                    return 5;
                }
                state + 1
            }
            fn permits(state:u8, current:bool, size:usize)->bool {
                state == 4 && current && size > 0 && size <= 16384
            }
        }
    };
}

include!("../../../../../crates/connect/src/fixed/window.rs");
macro_rules! executable { ($($item:item)*) => { $($item)* }; }
frame_decisions!(executable);
include!("policy.rs");
macro_rules! execute_policy {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($contract:tt)*] $body:block)*) => {
        $(pub(super) fn $name($($arg:$ty),*) -> $ret $body)*
    };
}
datagram_policy!(execute_policy);

pub(super) fn valid_length(n: usize) -> bool {
    bounded(n)
}

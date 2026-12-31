// Synthetic test-only controller. No sockets, secrets or provider.
include!("limits.rs");
macro_rules! execute {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:bool)
       [$($contract:tt)*] $body:block)*) => {
        $(fn $name($($arg:$ty),*) -> bool $body)*
    };
}
draft_limits!(execute);

include!("transition.rs");
macro_rules! rust_items { ($($item:item)*) => { $($item)* }; }
controller_types!(rust_items);
controller!(rust_items);
include!("record.rs");
record_policy!(rust_items);

impl Session {
    pub(crate) fn start(client: bool, active: u64, occupied: bool) -> Option<Self> {
        available(active, occupied).then(|| initial(client))
    }
    // Check the complete transition on a copy before consuming a nonce.
    pub(crate) fn preview_send(
        &self,
        now: u64,
        current: bool,
        len: u64,
        close: bool,
    ) -> Option<u64> {
        preview(*self, now, current, len, close)
    }
    pub(crate) fn settle_record(
        &mut self,
        now: u64,
        send: bool,
        accepted: bool,
        exact: bool,
        authenticated: bool,
        close: bool,
    ) -> (bool, bool, bool) {
        let (next, ok, retain, release) =
            settle(*self, now, send, accepted, exact, authenticated, close);
        *self = next;
        (ok, retain, release)
    }
    pub(crate) fn finished(&self) -> bool {
        finished(*self)
    }
    fn apply(&mut self, now: u64, current: bool, valid: bool, event: Event) -> bool {
        let (next, accepted) = transition(*self, now, current, valid, event);
        *self = next;
        accepted
    }
}
#[cfg(test)]
mod tests;
pub(crate) mod wire;

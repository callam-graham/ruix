// Each ledger
// belongs to one authenticated grant generation, with a single writer.
use std::collections::BTreeSet;
include!("freshness/policy.rs");
macro_rules! executable {
    (fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($post:tt)*] $body:block) => {
        fn $name($($arg:$ty),*) -> $ret $body
    };
}
freshness_policy!(executable);
#[cfg(target_os = "linux")]
reservation_policy!(executable);
#[cfg(target_os = "linux")]
delivery_policy!(executable);
#[cfg(target_os = "linux")]
fence_policy!(executable);
#[cfg(target_os = "linux")]
completion_policy!(executable);
#[cfg(target_os = "linux")]
drain_policy!(executable);
#[cfg(target_os = "linux")]
lanes_policy!(executable);
#[cfg(target_os = "linux")]
permit_policy!(executable);
#[cfg(target_os = "linux")]
driver_policy!(executable);
#[cfg(target_os = "linux")]
recovery_policy!(executable);
#[cfg(target_os = "linux")]
reply_policy!(executable);
#[cfg(target_os = "linux")]
packed_policy!(executable);
#[cfg(target_os = "linux")]
effect_policy!(executable);
#[cfg(target_os = "linux")]
transfer_policy!(executable);
#[cfg(target_os = "linux")]
application_policy!(executable);
type Id = [u8; 32];
#[derive(Default, Clone)]
struct Ledger<const LIMIT: usize> {
    spent: BTreeSet<Id>,
}

impl<const LIMIT: usize> Ledger<LIMIT> {
    // The continuation stands for a durable insert against an independently
    // current store. Discard this owner on uncertain commit.
    fn admit(
        &mut self,
        id: Id,
        authenticated: bool,
        current: bool,
        commit: impl FnOnce(Id) -> bool,
    ) -> bool {
        if !eligible(
            authenticated,
            current,
            self.spent.contains(&id),
            self.spent.len(),
            LIMIT,
        ) {
            return false;
        }
        if !commit(id) {
            return false;
        }
        self.spent.insert(id)
    }
}

#[test]
fn client_restarts_without_a_counter() {
    let mut live = Ledger::<2>::default();
    let mut durable = Ledger::<2>::default();
    let store = |d: &mut Ledger<2>, id| d.spent.insert(id);
    let first = [1; 32];
    let second = [2; 32];
    let third = [3; 32];
    for (authenticated, current) in [(false, true), (true, false)] {
        assert!(!live.admit(first, authenticated, current, |_| panic!(
            "unexpected write"
        )));
    }
    assert!(live.admit(first, true, true, |id| store(&mut durable, id)));
    // Restart with no remembered client floor. A repeated draw or captured
    // opening must be silent even if the previous session never finished.
    let mut restarted = durable.clone();
    assert!(!restarted.admit(first, true, true, |_| panic!("duplicate")));
    assert!(restarted.admit(second, true, true, |id| store(&mut durable, id)));
    assert!(!restarted.admit(third, true, true, |_| panic!("full")));
    assert!(durable.spent.contains(&first));
}

#[test]
fn commit_uncertainty_and_rollback() {
    let mut durable = Ledger::<4>::default();
    let mut owner = durable.clone();
    let mut stale = durable.clone();
    let id = [9; 32];
    assert!(!owner.admit(id, true, true, |n| {
        durable.spent.insert(n);
        false // Lost acknowledgement. Do not reply.
    }));
    drop(owner);
    assert!(!durable.admit(id, true, true, |_| panic!("replayed after restart")));
    // Negative control. A stale authority would accept exactly the same ID.
    assert!(stale.admit(id, true, true, |_| true));
}

#[cfg(target_os = "linux")]
pub(super) mod persistent;

#[cfg(target_os = "linux")]
pub(super) mod authority;

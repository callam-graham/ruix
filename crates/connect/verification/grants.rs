// Standalone specification. Each new watch channel gets a fresh ghost number.
// An installation and a channel are represented by mathematical integers.
use vstd::prelude::*;

verus! {
struct Registry {
    next: nat,
    live: Map<int, nat>,
}

enum Change {
    Grant(int),
    Revoke(int),
    Invalidate,
}

spec fn apply(r: Registry, change: Change) -> Registry {
    match change {
        Change::Grant(id) => Registry {
            next: r.next + 1,
            live: r.live.insert(id, r.next),
        },
        Change::Revoke(id) => Registry {
            next: r.next,
            live: r.live.remove(id),
        },
        Change::Invalidate => Registry { next: r.next, live: Map::empty() },
    }
}

spec fn current(r: Registry, id: int, token: nat) -> bool {
    r.live.contains_key(id) && r.live[id] == token
}

spec fn retired(r: Registry, id: int, token: nat) -> bool {
    token < r.next && !current(r, id, token)
}

proof fn issued(r: Registry, id: int)
    ensures
        current(apply(r, Change::Grant(id)), id, r.next),
        r.next < apply(r, Change::Grant(id)).next,
{}

// Starting with a previously issued token, all three changes retire it.
proof fn cancel(r: Registry, id: int, token: nat)
    requires token < r.next, current(r, id, token),
    ensures
        retired(apply(r, Change::Grant(id)), id, token),
        retired(apply(r, Change::Revoke(id)), id, token),
        retired(apply(r, Change::Invalidate), id, token),
{}

proof fn isolated(r: Registry, id: int, other: int, token: nat)
    requires id != other, current(r, id, token),
    ensures
        current(apply(r, Change::Grant(other)), id, token),
        current(apply(r, Change::Revoke(other)), id, token),
{}

spec fn run(r: Registry, changes: Seq<Change>) -> Registry
    decreases changes.len(),
{
    if changes.len() == 0 { r }
    else { run(apply(r, changes[0]), changes.drop_first()) }
}

proof fn no_revival(r: Registry, id: int, token: nat, changes: Seq<Change>)
    requires retired(r, id, token),
    ensures retired(run(r, changes), id, token),
    decreases changes.len(),
{
    if changes.len() > 0 {
        let after = apply(r, changes[0]);
        match changes[0] {
            Change::Grant(_) => {},
            Change::Revoke(_) => {},
            Change::Invalidate => {},
        }
        assert(retired(after, id, token));
        no_revival(after, id, token, changes.drop_first());
    }
}
}

fn main() {}

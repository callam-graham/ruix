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

// Rotation is one atomic administrative change, represented by its final map.
// The runtime also validates the user, service, generation and key history.
proof fn rotate(r: Registry, old: int, replacement: int, token: nat)
    requires old != replacement, !r.live.contains_key(replacement),
        token < r.next, current(r, old, token),
    ensures ({
        let next = apply(apply(r, Change::Revoke(old)), Change::Grant(replacement));
        retired(next, old, token) && current(next, replacement, r.next)
    }),
{}

// Model one channel's subscribers. Acquire happens while the map read lock
// still protects the entry. Each commit belongs to a subscribed attempt.
// Retiring the token blocks new subscribers. In-flight work may finish before
// the last receiver drops, even if it was already polling at retirement.
struct Drain {
    policy: Registry,
    holders: nat,
    commits: nat,
}

enum Event {
    Subscribe,
    DropReceiver,
    Commit,
    Update(Change),
}

spec fn step(s: Drain, id: int, token: nat, event: Event) -> Drain {
    match event {
        Event::Subscribe => if current(s.policy, id, token) {
            Drain { holders: s.holders + 1, ..s }
        } else { s },
        Event::DropReceiver => if s.holders > 0 {
            Drain { holders: (s.holders - 1) as nat, ..s }
        } else { s },
        Event::Commit => if s.holders > 0 {
            Drain { commits: s.commits + 1, ..s }
        } else { s },
        Event::Update(change) => Drain { policy: apply(s.policy, change), ..s },
    }
}

spec fn run_events(s: Drain, id: int, token: nat, events: Seq<Event>) -> Drain
    decreases events.len(),
{
    if events.len() == 0 { s }
    else { run_events(step(s, id, token, events[0]), id, token, events.drop_first()) }
}

proof fn no_commits_after_ack(s: Drain, id: int, token: nat, events: Seq<Event>)
    requires retired(s.policy, id, token), s.holders == 0,
    ensures ({
        let end = run_events(s, id, token, events);
        retired(end.policy, id, token) && end.holders == 0 && end.commits == s.commits
    }),
    decreases events.len(),
{
    if events.len() > 0 {
        let next = step(s, id, token, events[0]);
        match events[0] {
            Event::Update(change) => {
                match change {
                    Change::Grant(_) => {},
                    Change::Revoke(_) => {},
                    Change::Invalidate => {},
                }
            },
            _ => {},
        }
        assert(retired(next.policy, id, token));
        no_commits_after_ack(next, id, token, events.drop_first());
    }
}

}

fn main() {}

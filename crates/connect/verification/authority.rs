// One grant lineage under a serial, independently current witness. A policy
// head abstracts equality of the full policy digest and revision. Durable state
// can survive a lost acknowledgement. Restart never imports a local replay set.
use vstd::prelude::*;
verus! {
struct State {
    head: nat,
    epoch: nat,
    active: bool,
    ready: bool,
    spent: Set<int>,
}
enum Event {
    Open { epoch: nat, id: int, authenticated: bool, durable: bool, ack: bool },
    Revoke,
    Rotate(nat),
    Neighbor,
    Crash,
    Restore(nat),
}

spec fn allowed(s: State, epoch: nat, id: int, auth: bool, limit: nat) -> bool {
    s.ready && s.active && auth && epoch == s.epoch
        && s.spent.len() < limit && !s.spent.contains(id)
}

spec fn step(s: State, e: Event, limit: nat) -> (State, bool) {
    match e {
        Event::Open { epoch, id, authenticated, durable, ack } => {
            if !allowed(s, epoch, id, authenticated, limit) { (s, false) }
            else if !durable { (State { ready: false, ..s }, false) }
            else { (State { spent: s.spent.insert(id), ready: ack, ..s }, ack) }
        },
        Event::Revoke => (State { active: false, head: s.head + 1, ..s }, false),
        Event::Rotate(g) => if s.ready && s.active && g > s.epoch {
            (State { epoch: g, head: s.head + 1, spent: Set::empty(), ..s }, false)
        } else { (s, false) },
        Event::Neighbor => (State { head: s.head + 1, ..s }, false),
        Event::Crash => (State { ready: false, ..s }, false),
        Event::Restore(h) => (State { ready: h == s.head, ..s }, false),
    }
}

spec fn run(s: State, events: Seq<Event>, n: nat) -> State
    decreases events.len(),
{
    if events.len() == 0 { s }
    else { run(step(s,events[0],n).0, events.drop_first(), n) }
}

proof fn commit_before_accept(s: State, g: nat, id: int, auth: bool, durable: bool, ack: bool, n: nat)
    ensures ({
        let r = step(s,Event::Open {epoch:g,id,authenticated:auth,durable,ack},n);
        (r.1 ==> (durable && ack && allowed(s,g,id,auth,n) && r.0.spent.contains(id)))
        && (allowed(s,g,id,auth,n) && (!durable || !ack) ==> (!r.1 && !r.0.ready))
        && (allowed(s,g,id,auth,n) && durable ==> r.0.spent.contains(id))
    }),
{}

proof fn bounded(s: State, e: Event, n: nat)
    requires s.spent.len() <= n,
    ensures step(s,e,n).0.spent.len() <= n,
{
    match e {
        Event::Open {epoch,id,authenticated,durable,ack} => {
            if allowed(s,epoch,id,authenticated,n) {
                assert(s.spent.insert(id).len() == s.spent.len()+1);
            }
        },
        _ => {},
    }
}

proof fn history(s: State, events: Seq<Event>, n: nat)
    ensures ({
        let end = run(s,events,n);
        end.head >= s.head && end.epoch >= s.epoch
        && (!s.active ==> !end.active)
        && (end.epoch == s.epoch ==> s.spent.subset_of(end.spent))
    }),
    decreases events.len(),
{
    if events.len() > 0 {
        let next = step(s,events[0],n).0;
        match events[0] {
            Event::Open {epoch,id,authenticated,durable,ack} => {
                assert(s.spent.subset_of(s.spent.insert(id)));
            },
            Event::Rotate(_) => {},
            _ => {},
        }
        assert(next.epoch == s.epoch ==> s.spent.subset_of(next.spent));
        history(next,events.drop_first(),n);
    }
}

proof fn replay_after_any_recovery(s: State, events: Seq<Event>, id: int, n: nat)
    requires s.spent.contains(id),
    ensures !allowed(run(s,events,n),s.epoch,id,true,n),
{
    history(s,events,n);
}

proof fn revoked_snapshot_stays_closed(s: State, events: Seq<Event>, id: int, n: nat)
    ensures ({
        let end = run(step(s,Event::Revoke,n).0,events,n);
        !step(end,Event::Restore(s.head),n).0.ready && !allowed(end,s.epoch,id,true,n)
    }),
{
    history(step(s,Event::Revoke,n).0,events,n);
}
}
fn main() {}

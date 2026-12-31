use vstd::prelude::*;
include!("../src/decision.rs");

macro_rules! checked {
    (fn $a:ident($ok:ident: bool, $active:ident: bool, $epoch:ident: u64, $offered:ident: u64, $floor:ident: u64, $session:ident: u64) -> bool $one:block
     fn $b:ident($auth:ident: bool, $high:ident: u64, $seen:ident: u64, $n:ident: u64) -> bool $two:block) => {
        verus! {
            fn $a($ok: bool, $active: bool, $epoch: u64, $offered: u64, $floor: u64, $session: u64) -> (allowed: bool)
                ensures allowed <==> ($ok && $active && $epoch == $offered && $session > $floor),
                        !$active || $offered != $epoch || $session <= $floor ==> !allowed,
            $one
            fn $b($auth: bool, $high: u64, $seen: u64, $n: u64) -> (allowed: bool)
                ensures allowed <==> ($auth && $n > $seen && $n + 64 > $high),
                        $n <= $seen ==> !allowed,
            $two
        }
    }
}
decisions!(checked);
fn main() {}

// Abstract committed session history. Crashes discard the active window,
// leaving this record unchanged. Rotation uses a strictly newer generation.
verus! {
struct State { epoch: nat, floor: nat, active: bool }
enum Event { Commit(nat), Restart, Rotate, Revoke }

spec fn step(s: State, e: Event) -> State {
    match e {
        Event::Commit(n) => if s.active && n > s.floor {
            State { epoch:s.epoch, floor:n, active:true }
        } else { s },
        Event::Restart => s,
        Event::Rotate => State { epoch:s.epoch + 1, floor:0, active:true },
        Event::Revoke => State { epoch:s.epoch, floor:s.floor, active:false },
    }
}
spec fn closed(s: State, epoch:nat, session:nat) -> bool {
    epoch < s.epoch || (epoch == s.epoch && (!s.active || session <= s.floor))
}
spec fn run(s: State, events:Seq<Event>) -> State
    decreases events.len(),
{
    if events.len()==0 { s } else { run(step(s,events[0]),events.drop_first()) }
}
proof fn commit_excludes_reopen(s:State, n:nat)
    ensures closed(step(s,Event::Commit(n)),s.epoch,n),
            closed(step(s,Event::Revoke),s.epoch,n),
            closed(step(s,Event::Rotate),s.epoch,n),
{}
proof fn no_reopen(s:State, epoch:nat, n:nat, events:Seq<Event>)
    requires closed(s,epoch,n),
    ensures closed(run(s,events),epoch,n),
    decreases events.len(),
{
    if events.len()>0 {
        let next=step(s,events[0]);
        match events[0] {
            Event::Commit(_) => {}, Event::Restart => {}, Event::Rotate => {}, Event::Revoke => {},
        }
        assert(closed(next,epoch,n));
        no_reopen(next,epoch,n,events.drop_first());
    }
}
}

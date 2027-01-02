use vstd::prelude::*;
include!("../../../docs/application-transport/providers/src/handshake/freshness/policy.rs");
macro_rules! checked {
    (fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$ret:ty)
       [$($post:tt)*] $body:block) => {
        verus! {
            fn $name($($arg:$ty),*) -> ($out:$ret)
                ensures $($post)*,
            $body
        }
    };
}
freshness_policy!(checked);
reservation_policy!(checked);
delivery_policy!(checked);
fence_policy!(checked);
completion_policy!(checked);
drain_policy!(checked);
lanes_policy!(checked);
permit_policy!(checked);
driver_policy!(checked);
recovery_policy!(checked);
reply_policy!(checked);
packed_policy!(checked);
effect_policy!(checked);
transfer_policy!(checked);
application_policy!(checked);
verus! {
    // IDs are abstract. The store must preserve every committed ID until
    // the generation changes. Replies require a successful durable write.
    spec fn accepted(spent:Set<int>,id:int,active:bool,generation:int,
                     presented:int,authenticated:bool,limit:nat,committed:bool)->bool {
        active && generation==presented && authenticated && committed
        && spent.len()<limit && !spent.contains(id)
    }

    proof fn replay(spent:Set<int>,later:Set<int>,id:int,g:int,limit:nat)
        requires spent.insert(id).subset_of(later),
        ensures !accepted(later,id,true,g,g,true,limit,true),
    {
        assert(spent.insert(id).contains(id));
    }

    proof fn denied(spent:Set<int>,id:int,g:int,limit:nat,new_generation:int)
        requires g<new_generation,
        ensures
            !accepted(spent,id,true,g,g,true,limit,false),
            !accepted(spent,id,false,g,g,true,limit,true),
            !accepted(Set::empty(),id,true,new_generation,g,true,limit,true),
    {}
}
fn main() {}

verus! {
    // Replay any finite completion trace through the actual lab transition.
    // A cancelled or indeterminate operation supplies success=false.
    fn trace(events: &Vec<(u8,bool)>) -> (stage:u8)
        ensures
            stage == 3 <==> (events.len() == 3
                && events[0] == (1u8,true)
                && events[1] == (2u8,true)
                && events[2] == (3u8,true)),
            events.len() > 3 ==> stage == 4,
    {
        let mut i = 0usize;
        let mut state = 0u8;
        while i < events.len()
            invariant
                i <= events.len(),
                state <= 4,
                state == 0 <==> i == 0,
                state == 1 <==> (i == 1 && events[0] == (1u8,true)),
                state == 2 <==> (i == 2 && events[0] == (1u8,true)
                    && events[1] == (2u8,true)),
                state == 3 <==> (i == 3 && events[0] == (1u8,true)
                    && events[1] == (2u8,true) && events[2] == (3u8,true)),
            decreases events.len() - i,
        {
            let (event, success) = events[i];
            state = step(state, event, success);
            i += 1;
        }
        state
    }
}

verus! {
    // Compose the two executable bodies for one request. Inputs describe
    // the same grant and opening. The transaction and I/O supply the facts.
    fn delivery(seen:bool, used:u64, limit:u64, authenticated:bool,
                head_matches:bool, durable_ack:bool, confirmed:bool,
                record_valid:bool, still_current:bool, owner:u64, observed:u64, live:bool) -> (dispatch:bool)
        ensures dispatch <==> (!seen && used < limit && authenticated
            && head_matches && durable_ack && confirmed && record_valid && still_current
            && owner == observed && live),
    {
        let count = reserve_count(seen, used, limit);
        let reserved = step(0, 1, authenticated && head_matches && count != 0 && durable_ack);
        let ready = step(reserved, 2, confirmed);
        complete(ready, owner, observed, live, record_valid && still_current)
    }
}

verus! {
    // The first successful claim invalidates every outstanding completion
    // from that owner, even at a later nondecreasing durable epoch.
    fn handoff(old:u64, later:u64, stage:u8, valid:bool, live:bool)
    {
        let new = claim_epoch(old, old);
        if new != 0 {
            let retry = claim_epoch(new, old);
            assert(retry == 0);
            if later >= new {
                let stale = complete(stage, old, later, live, valid);
                assert(!stale);
            }
        }
        let cancelled = complete(stage, old, later, false, valid);
        assert(!cancelled);
    }
}

verus! {
    // Start after the first confirmed handoff. Each later entry supplies
    // a proposed predecessor and whether the write actually persisted.
    // Recovery reads that persisted value, even when the reply was lost.
    fn recovered_owner(retired:u64, initial:u64, claims:&Vec<(u64,bool)>) -> (current:u64)
        requires retired < initial,
        ensures current >= initial, current > retired,
    {
        let mut i=0usize;
        let mut owner=initial;
        while i < claims.len()
            invariant i <= claims.len(), owner >= initial, retired < owner,
            decreases claims.len() - i,
        {
            let (previous, persisted) = claims[i];
            let next=claim_epoch(owner, previous);
            if persisted && next != 0 {
                owner=next;
            }
            let stale=complete(2, retired, owner, true, true);
            assert(!stale);
            i+=1;
        }
        owner
    }
}

verus! {
    // One old reservation. Inputs can be repeated, delayed or lost.
    // 1 acquire, 2 cancel, 3 deliver permit, 4 backend finished,
    // 5 release, 6 administrative request/retry, other events stutter.
    // "matches" includes the durable key, epoch, policy and operation checks.
    fn asynchronous_dispatch(events:&Vec<(u8,bool)>) {
        let mut i=0usize;
        let mut slot=0u8;
        let mut phase=0u8;
        let mut used=false;
        let mut retired=false;
        let mut dispatched=false;
        let mut cancelled=false;
        while i < events.len()
            invariant
                i <= events.len(),
                slot <= 3,
                phase <= 3,
                retired ==> slot == 0,
                slot != 0 ==> used,
                used && slot == 0 ==> phase == 3,
                phase == 2 ==> (slot == 1 || slot == 2),
                dispatched ==> phase >= 2,
                cancelled ==> (phase == 1 || phase == 3),
                slot == 3 ==> phase == 3,
            decreases events.len()-i,
        {
            let (event, matches)=events[i];
            let held=slot == 1 || slot == 2;
            if event == 1 {
                let next=drain(slot,1,matches && !used && !retired);
                if next != 4 {
                    assert(!retired && !used && slot == 0);
                    slot=next;
                    used=true;
                }
            } else if event == 2 {
                if phase == 0 { cancelled=true; }
                phase=permit(phase,1);
            } else if event == 3 && used && matches {
                let next=permit(phase,2);
                if phase == 0 && next == 2 {
                    assert(!retired && !dispatched && !cancelled && used);
                    dispatched=true;
                }
                phase=next;
            } else if event == 4 && matches {
                phase=permit(phase,3);
            } else if event == 5 && phase == 3 {
                let next=drain(slot,2,matches);
                if next != 4 { slot=next; }
            } else if event == 6 {
                let next=drain(slot,3,matches);
                if next == 0 {
                    assert(!held && phase != 2);
                    retired=true;
                }
                if next != 4 { slot=next; }
            }
            i+=1;
        }
    }
}

verus! {
    // The actual driver's entire decision path for a single opening. Each
    // completion can fail, arrive late, repeat, or never arrive.
    fn driver_history(owner:u64,events:&Vec<(u8,bool,u64)>) {
        let mut i=0usize;
        let mut s=0u8;
        let mut reserved=false;
        let mut confirmed=false;
        let mut checked=false;
        let mut cancelled=false;
        let mut ran=false;
        let mut finished=false;
        while i<events.len()
            invariant
                i<=events.len(), s<=8,
                (1<=s && s<=7) ==> reserved,
                (2<=s && s<=7) ==> confirmed,
                (3<=s && s<=7) ==> checked,
                s==4 ==> cancelled,
                cancelled ==> s>=4,
                ran ==> s>=5,
                finished ==> ran && s>=6,
                s==5 ==> ran && !finished,
                (s==6 || s==7) ==> (cancelled && !ran) || (ran && finished),
            decreases events.len()-i,
        {
            let (event,ok,observed)=events[i];
            let n=drive(s,event,ok,owner,observed);
            if n==1 { reserved=true; }
            if n==2 { confirmed=true; }
            if n==3 {
                assert(owner==observed && ok && confirmed && reserved);
                checked=true;
            }
            if n==4 {cancelled=true;}
            if s==3 && n==5 {
                assert(checked && confirmed && reserved && ok && !ran && !cancelled);
                ran=true;
            }
            if s==5 && n==6 {
                assert(event==5 && ok);
                finished=true;
            }
            if n==6 {
                assert((ran && finished) || (!ran && cancelled));
            }
            if s==7 || s==8 {assert(n==s);}
            s=n;
            i+=1;
        }
    }

    // One flag per distinct grant. Matching release includes the exact
    // ticket. Recovery also requires positive process termination evidence.
    fn two_grant_history(events:&Vec<(u8,bool,bool)>) {
        let mut i=0usize;
        let mut s=0u8;
        let mut a=false;
        let mut b=false;
        while i<events.len()
            invariant
                i<=events.len(), s<=3,
                (s==1 || s==2) <==> a || b,
            decreases events.len()-i,
        {
            let (event,second,valid)=events[i];
            let count:u8=if a && b {2} else if a || b {1} else {0};
            let held=if second {b} else {a};
            let matched=valid && (if event==1 {!held} else if event==3 {true} else {held});
            let n=lanes(s,count,event,matched);
            if n!=4 {
                assert(valid);
                if event==3 {
                    if n==0 {assert(!a && !b);}
                    else {assert(n==2 && (a || b));}
                } else {
                    if event==1 {assert(s<2 && !held);}
                    else {assert((event==2 || event==4) && held);}
                    if second {b=event==1;} else {a=event==1;}
                }
                if s==2 {assert(n==2 || n==3);}
                if s==3 {assert(event==3);}
                s=n;
            }
            i+=1;
        }
    }
}

verus! {
    // One complete gateway path interleaved with a competing grant.
    // An acquire may persist long before its reply. A lost reply does not
    // release anything. Only a matched supervisor observation can reap.
    // Events 0..6 follow drive. 7 requests retirement, 8 issues a permit,
    // 9 observes exit, 10/11 acquire/release the other grant, 12 loses I/O.
    fn fenced_driver(events:&Vec<(u8,bool,u64)>,owner:u64) {
        let mut i=0usize;
        let mut s=0u8;
        let mut slot=0u8;
        let mut mine=false;
        let mut other=false;
        let mut retired=false;
        let mut ran=false;
        let mut stopped=false;
        while i<events.len()
            invariant
                i<=events.len(), s<=8, slot<=3,
                (slot==1 || slot==2) <==> (mine || other),
                retired ==> slot==0,
                s==5 ==> mine,
                s==6 ==> mine,
                ran ==> s>=5,
                stopped ==> s==8,
                mine ==> s>=3 && s!=7,
            decreases events.len()-i,
        {
            let (event,valid,observed)=events[i];
            let count:u8=if mine && other {2} else if mine || other {1} else {0};
            if event==7 {
                let n=lanes(slot,count,3,valid);
                if n!=4 {
                    if n==0 {
                        assert(!mine && !other && s!=5);
                        retired=true;
                    }
                    slot=n;
                }
            } else if event==8 || event==10 {
                let first=event==8;
                let eligible=if first {!mine && (s==3 || s==4)} else {!other};
                let n=lanes(slot,count,1,valid && !retired && eligible);
                if n!=4 {
                    if first {mine=true;} else {other=true;}
                    slot=n;
                }
            } else if event==11 {
                let n=lanes(slot,count,2,valid && other);
                if n!=4 {slot=n; other=false;}
            } else if event==9 {
                let n=lanes(slot,count,4,valid && mine);
                if n!=4 {
                    assert(valid);
                    stopped=true;
                    s=8;
                    mine=false;
                    slot=n;
                }
            } else if event==6 && s==6 {
                let n=lanes(slot,count,2,valid && mine);
                if n!=4 {
                    mine=false;
                    slot=n;
                    s=drive(s,6,true,owner,observed);
                }
            } else {
                let success=valid && (event!=4 || mine);
                let n=drive(s,event,success,owner,observed);
                if s==3 && n==5 {
                    assert(mine && !retired && !stopped && !ran);
                    ran=true;
                }
                s=n;
            }
            i+=1;
        }
    }
}

verus! {
    // I/O completions form a prefix of this connection's issued requests.
    // A mismatch closes the channel, so a later reply cannot repair a gap.
    fn reply_history(owner:u64, replies:&Vec<(u64,u64)>) {
        let mut i=0usize;
        let mut previous=0u64;
        while i < replies.len()
            invariant i<=replies.len(), previous==i,
            decreases replies.len()-i,
        {
            let (source,sequence)=replies[i];
            let next=accept_reply(owner,source,previous,sequence);
            if next==0 {return;}
            assert(source==owner && sequence==i+1);
            let duplicate=accept_reply(owner,source,next,sequence);
            assert(duplicate==0);
            previous=next;
            i+=1;
        }
    }

    // Both effects of recovery are in one immediate transaction. On a
    // lost acknowledgement the same receipt cannot advance twice.
    fn replacement(stored:u64, expected:u64, count:u8, pending:bool,
                   exact:bool, exclusive:bool, persisted:bool) {
        let next=recover_owner(stored,expected,count,pending,exact,exclusive);
        if next!=0 {
            assert(exclusive && exact && pending && count==1 && stored==expected);
            let durable=if persisted {next} else {stored};
            let remaining=if persisted {0u8} else {count};
            let retry=recover_owner(durable,expected,remaining,pending,exact,exclusive);
            assert(persisted ==> retry==0 && durable>expected);
            assert(!persisted ==> retry==next && remaining==1);
        }
    }

    fn packed_ranges(state:u8,count:u8,admin:u8,event:u8,matched:bool) {
        let end=packed_end(state,count,admin);
        if end==0 {return;}
        let n=lanes(state,count,event,matched);
        if n==4 {return;}
        if event==1 {
            assert(end+72<=578 && count<8);
        }
        if event==2 || event==4 {
            assert(end>=74 && count>=1);
            if count==8 {assert(end==578);}
        }
    }
}

verus! {
    fn capacity_history(events:&Vec<(u8,bool)>) {
        let mut i=0usize;
        let mut state=0u8;
        let mut count=0u8;
        while i<events.len()
            invariant i<=events.len(), state<=3, count<=8,
                (state==1 || state==2) <==> count>0,
            decreases events.len()-i,
        {
            let (event,matched)=events[i];
            let n=lanes(state,count,event,matched);
            if n!=4 {
                if event==1 {
                    count+=1;
                } else if event==2 || event==4 {
                    if count>1 {assert(n==1 || n==2);}
                    count-=1;
                } else {
                    assert(event==3);
                    assert(n==0 ==> count==0);
                }
                state=n;
            }
            i+=1;
        }
    }

    fn durable_fence(owner:u64,fenced:u64,holders:u8,pending:bool,
                     all_external:bool,queued:u64) {
        let ok=transfer(owner,fenced,pending,all_external,holders);
        let delayed=effect(fenced,owner,queued,false);
        let relabeled=effect(fenced,fenced,owner,false);
        let duplicate=effect(fenced,fenced,queued,true);
        let retry=transfer(fenced,fenced,pending,all_external,holders);
        assert(!duplicate && !retry);
        if ok {
            assert(!delayed && !relabeled);
            assert(pending && all_external && holders>0);
        }
    }
}

verus! {
    fn selah_dispatch(owner:u64, observed:u64, admitted:bool, confirmed:bool,
                      current:bool, held:bool, requests:&Vec<(bool,u8,u8)>) {
        let a=drive(0,1,admitted,owner,owner);
        let b=drive(a,2,confirmed,owner,owner);
        let c=drive(b,3,current,owner,observed);
        let d=drive(c,4,held,owner,observed);
        assert(d==5 ==> admitted && confirmed && current && owner==observed && held);
        let mut i=0usize;
        let mut next=0u8;
        while i<requests.len()
            invariant i<=requests.len(), next==i, next<=17,
                d==5 ==> admitted && confirmed && current && owner==observed && held,
            decreases requests.len()-i,
        {
            let (live,service,requested)=requests[i];
            let ok=application_step(d,live,service,requested,next);
            if !ok {return;}
            assert(admitted && confirmed && current && owner==observed && held && live);
            assert(service==1 && requested==i && requested<=16);
            next+=1;
            i+=1;
        }
    }
}

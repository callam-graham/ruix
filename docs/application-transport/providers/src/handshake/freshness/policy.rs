// One authenticated pair for one grant generation. No eviction.
macro_rules! freshness_policy {
    ($emit:ident) => {
        $emit! {
            fn eligible(authenticated:bool,current:bool,seen:bool,used:usize,limit:usize)->(ok:bool)
            [ok <==> (authenticated && current && !seen && used<limit)]
            {
                authenticated && current && !seen && used<limit
            }
        }
    };
}

// Zero is refusal. The first admitted session has count one.
macro_rules! reservation_policy {
    ($emit:ident) => {
        $emit! {
            fn reserve_count(seen:bool,used:u64,limit:u64)->(next:u64)
            [(next == 0 <==> (seen || used >= limit))
              && (next > 0 ==> (next == used + 1 && next <= limit))]
            {
                if seen || used >= limit { 0 } else { used + 1 }
            }
        }
    };
}

// Single-request lab session. Events 1..3 are authenticated reservation,
// mutual confirmation and checked delivery. Four is terminal refusal.
macro_rules! delivery_policy {
    ($emit:ident) => {
        $emit! {
            fn step(stage:u8,event:u8,success:bool)->(next:u8)
            [(next == 1 <==> stage == 0 && event == 1 && success)
             && (next == 2 <==> stage == 1 && event == 2 && success)
             && (next == 3 <==> stage == 2 && event == 3 && success)
             && (next == 1 || next == 2 || next == 3 || next == 4)]
            {
                if success && stage < 3 && event == stage + 1 { event } else { 4 }
            }
        }
    };
}

// The trusted administrator names the previous epoch. Never wrap or reuse it.
macro_rules! fence_policy {
    ($emit:ident) => {
        $emit! {
            fn claim_epoch(stored:u64,previous:u64)->(next:u64)
            [(next == 0 <==> (stored != previous || stored == u64::MAX))
             && (next != 0 ==> (next == stored + 1 && next > previous))]
            {
                if stored != previous || stored == u64::MAX { 0 } else { stored + 1 }
            }
        }
    };
}
macro_rules! completion_policy {
    ($emit:ident) => {
        $emit! {
            fn complete(stage:u8,owner:u64,current:u64,live:bool,valid:bool)->(dispatch:bool)
            [dispatch <==> (stage == 2 && owner == current && live && valid)]
            {
                step(stage,3,owner == current && live && valid) == 3
            }
        }
    };
}

// One backend effect at a time. States: idle, held, draining, drained.
// Events: acquire, release, administrative change. Four means refusal.
// The worker commits the transition before returning the result.
macro_rules! drain_policy {
    ($emit:ident) => {
        $emit! {
            fn drain(state:u8,event:u8,matched:bool)->(next:u8)
            [(next == 0 <==> matched && ((event == 2 && state == 1)
                || (event == 3 && (state == 0 || state == 3))))
             && (next == 1 <==> matched && event == 1 && state == 0)
             && (next == 2 <==> matched && event == 3 && state == 1)
             && (next == 3 <==> matched && event == 2 && state == 2)
             && next <= 4]
            {
                if !matched { 4 }
                else if event == 1 && state == 0 { 1 }
                else if event == 2 && state == 1 { 0 }
                else if event == 2 && state == 2 { 3 }
                else if event == 3 && state == 1 { 2 }
                else if event == 3 && (state == 0 || state == 3) { 0 }
                else { 4 }
            }
        }
    };
}

// Waiting, cancelled, running, ready to release. Dispatch occurs only on
// the edge from waiting to running. Cancellation cannot release running work.
macro_rules! permit_policy {
    ($emit:ident) => {
        $emit! {
            fn permit(phase:u8,event:u8)->(next:u8)
            [next == (if event == 1 && phase == 0 { 1u8 }
                      else if event == 2 && phase == 0 { 2u8 }
                      else if event == 2 && phase == 1 { 3u8 }
                      else if event == 3 && phase == 2 { 3u8 }
                      else { phase })]
            {
                if event == 1 && phase == 0 { 1 }
                else if event == 2 && phase == 0 { 2 }
                else if (event == 2 && phase == 1) || (event == 3 && phase == 2) { 3 }
                else { phase }
            }
        }
    };
}

// Up to eight independent effects. Event 4 requires supervisor evidence.
// All holders share one administrative barrier.
macro_rules! lanes_policy {
    ($emit:ident) => {
        $emit! {
            fn lanes(state:u8,count:u8,event:u8,matched:bool)->(next:u8)
            [next <= 4
             && (next == 0 <==> matched && ((event == 3 && (state == 0 || state == 3) && count == 0)
                 || ((event == 2 || event == 4) && state == 1 && count == 1)))
             && (next == 1 <==> matched && ((event == 1 && ((state == 0 && count == 0) || (state == 1 && 1 <= count < 8)))
                 || ((event == 2 || event == 4) && state == 1 && 2 <= count <= 8)))
             && (next == 2 <==> matched && ((event == 3 && state == 1 && 1 <= count <= 8)
                 || ((event == 2 || event == 4) && state == 2 && 2 <= count <= 8)))
             && (next == 3 <==> matched && (event == 2 || event == 4) && state == 2 && count == 1)]
            {
                let held = state == 1 || state == 2;
                if !matched || state > 3 || count > 8 || held != (count != 0) { 4 }
                else if event == 1 && state == 1 && count < 8 { 1 }
                else if (event == 2 || event == 4) && count > 1 { state }
                else { drain(state,if event == 4 { 2 } else { event },true) }
            }
        }
    };
}

// Driver phases: 0 start, 1 reserved, 2 confirmed, 3 waiting for permit,
// 4 cancelled while waiting, 5 running, 6 releasing, 7 done, 8 stopped.
// Events: 0 cancel, 1 reservation, 2 confirmation, 3 head reply, 4 grant,
// 5 backend completion, 6 release acknowledgement. Unknowns fail closed.
macro_rules! driver_policy {
    ($emit:ident) => {
        $emit! {
            fn drive(s:u8,e:u8,ok:bool,owner:u64,observed:u64)->(n:u8)
            [n <= 8 && n != 0
             && (n == 1 <==> s == 0 && e == 1 && ok)
             && (n == 2 <==> s == 1 && e == 2 && ok)
             && (n == 3 <==> s == 2 && e == 3 && ok && owner == observed)
             && (n == 4 <==> (s == 3 || s == 4) && e == 0)
             && (n == 5 <==> (s == 3 && e == 4 && ok) || (s == 5 && e == 0))
             && (n == 6 <==> (s == 4 && e == 4 && ok) || (s == 5 && e == 5 && ok))
             && (n == 7 <==> s == 7 || (s == 6 && e == 6 && ok))]
            {
                if s == 7 { 7 }
                else if s < 2 && step(s,e,ok) == 1 { 1 }
                else if s < 2 && step(s,e,ok) == 2 { 2 }
                else if e == 3 && complete(s,owner,observed,true,ok) { 3 }
                else if (s == 3 || s == 4) && e == 0 { 4 }
                else if s == 5 && e == 0 { 5 }
                else if (s == 3 || s == 4) && e == 4 && ok {
                    if permit(if s == 3 {0} else {1},2) == 2 {5} else {6}
                }
                else if s == 5 && e == 5 && ok && permit(2,3) == 3 {6}
                else if s == 6 && e == 6 && ok {7}
                else {8}
            }
        }
    };
}

// Recovery is local administration, never a gateway RPC. A single exact
// holder, a pending handoff and exclusive replacement custody are required.
macro_rules! recovery_policy {
    ($emit:ident) => {
        $emit! {
            fn recover_owner(stored:u64,expected:u64,count:u8,pending:bool,exact:bool,exclusive:bool)->(next:u64)
            [(next != 0 <==> stored == expected && stored < u64::MAX && count == 1 && pending && exact && exclusive)
            && (next != 0 ==> next == stored + 1)]
            {
                if count == 1 && pending && exact && exclusive {claim_epoch(stored,expected)} else {0}
            }
        }
    };
}

// Advance only on the next completion for this owner. Zero is terminal.
macro_rules! reply_policy {
    ($emit:ident) => {
        $emit! {
            fn accept_reply(owner:u64,received:u64,previous:u64,sequence:u64)->(next:u64)
            [(next != 0 <==> owner==received && sequence == previous+1)
             && (next != 0 ==> next == sequence && next > previous)]
            {
                if owner==received && previous<u64::MAX && sequence==previous+1 {sequence} else {0}
            }
        }
    };
}

// Validate the packed header before computing any key range. The returned
// exclusive end delimits full 72-byte keys before the administrative bytes.
macro_rules! packed_policy {
    ($emit:ident) => {
        $emit! {
            fn packed_end(state:u8,count:u8,admin:u8)->(end:usize)
            [(end != 0 <==> state <= 3 && count <= 8
               && ((state == 1 || state == 2) <==> count > 0)
               && ((state < 2 && admin == 0) || (state >= 2 && (admin == 1 || admin == 2))))
             && (end != 0 ==> end == 2 + 72 * count && end <= 578)]
            {
                if state>3 || count>8 || ((state==1 || state==2)!=(count>0))
                  || (state<2 && admin!=0) || (state>=2 && admin!=1 && admin!=2) {0}
                else {2+72*(count as usize)}
            }
        }
    };
}

// The external application accepts a queued operation once and only under
// the current epoch. The caller writes its result and receipt atomically.
macro_rules! effect_policy {
    ($emit:ident) => {
        $emit! {
            fn effect(stored:u64,caller:u64,queued:u64,committed:bool)->(allow:bool)
            [allow <==> stored==caller && caller==queued && !committed]
            { stored==caller && caller==queued && !committed }
        }
    };
}
macro_rules! transfer_policy {
    ($emit:ident) => {
        $emit! {
            fn transfer(owner:u64,fenced:u64,pending:bool,all_external:bool,holders:u8)->(allow:bool)
            [allow <==> fenced==owner+1 && pending && all_external && 1<=holders<=8]
            { owner<u64::MAX && fenced==owner+1 && pending && all_external && holders>0 && holders<=8 }
        }
    };
}

// One in-order Selah range or the final progress update per live check.
macro_rules! application_policy {
    ($emit:ident) => {
        $emit! {
            fn application_step(stage:u8, live:bool, service:u8, requested:u8, next:u8)->(allow:bool)
            [allow <==> stage==5 && live && service==1 && requested==next && next<=16]
            { stage==5 && live && service==1 && requested==next && next<=16 }
        }
    };
}

use vstd::prelude::*;
include!("../src/draft/transition.rs");
include!("../src/draft/limits.rs");
controller_types!(verus);
macro_rules! guards {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:bool)
       [$($contract:tt)*] $body:block)*) => {
        verus! {
            $(fn $name($($arg:$ty),*) -> ($out:bool)
                ensures $($contract)*,
            $body)*
        }
    };
}
draft_limits!(guards);

verus! {
spec fn bounded(d: Direction) -> bool {
    d.queued <= 8 && d.next <= 1048576 && d.bytes <= 8589934592 &&
    d.packets <= 4294967296 && (d.next == 1048576 ==> d.closed)
}

spec fn well_formed(s: Session) -> bool {
    bounded(s.rx) && bounded(s.tx) && s.completed <= 4 &&
    s.held == (s.tx.queued + s.rx.queued) * 16411 && s.held <= 1048576 &&
    s.received_this_turn <= 64 && s.progress <= s.seen && s.since <= s.seen &&
    (s.failed ==> s.held == 0) &&
    (s.completed < 4 ==> !s.rx.closed && !s.tx.closed && s.held == 0)
}

spec fn done(s: Session) -> bool {
    !s.failed && s.tx.closed && s.rx.closed && s.held == 0
}

spec fn permitted(s: Session, now: u64, e: Event) -> bool {
    s.seen <= now && now < 3600000 &&
    (if s.completed == 4 { now - s.progress < 60000 } else { now < 10000 }) &&
    (!(s.tx.closed || s.rx.closed) || now - s.since < 5000) &&
    match e {
        Event::Flight {send, kind, len} => s.completed < 4 && kind == s.completed + 1 &&
            send == (s.client == (kind == 1 || kind == 3)) &&
            len == (if kind == 1 { 1248nat } else if kind == 2 { 1152 } else { 32 }),
        Event::Record {send, seq, len, close} => {
            let d = if send { s.tx } else { s.rx };
            s.completed == 4 && !d.closed && d.queued < 8 && d.next == seq &&
            d.bytes + len <= 8589934592 &&
            (if close { len == 0 && seq < 1048576 } else { 1 <= len <= 16384 && seq < 1048575 })
        },
        Event::Packet(incoming) => if incoming {
            s.rx.packets < 4294967296 && s.received_this_turn < 64
        } else { s.tx.packets < 4294967296 },
        Event::Drain(send) => (if send { s.tx } else { s.rx }).queued > 0,
        Event::Tick | Event::NewTurn => true,
        Event::Abort => false,
    }
}

spec fn effect(s: Session, t: Session, now: u64, e: Event) -> bool {
    let base = Session { seen: now, ..s };
    match e {
        Event::Flight {kind, ..} => t == Session { completed: kind, progress: now, ..base },
        Event::Record {send, len, close, ..} => {
            let a = if send { s.tx } else { s.rx };
            let b = if send { t.tx } else { t.rx };
            b.next == a.next + 1 && b.bytes == a.bytes + len && b.closed == close &&
            b.queued == a.queued + 1 && b.packets == a.packets &&
            t == Session { tx: if send { b } else { s.tx }, rx: if send { s.rx } else { b },
                held: t.held, progress: now,
                since: if close && !s.tx.closed && !s.rx.closed { now } else { s.since }, ..base }
        },
        Event::Drain(send) => {
            let a = if send { s.tx } else { s.rx };
            let b = if send { t.tx } else { t.rx };
            b.queued + 1 == a.queued && a == Direction { queued: a.queued, ..b } &&
            t == Session { tx: if send { b } else { s.tx }, rx: if send { s.rx } else { b },
                held: t.held, ..base }
        },
        Event::Packet(incoming) => if incoming {
            t.rx.packets == s.rx.packets + 1 && t.received_this_turn == s.received_this_turn + 1 &&
            t == Session { rx: Direction { packets: t.rx.packets, ..s.rx },
                received_this_turn: t.received_this_turn, ..base }
        } else {
            t.tx.packets == s.tx.packets + 1 &&
            t == Session { tx: Direction { packets: t.tx.packets, ..s.tx }, ..base }
        },
        Event::NewTurn => t == Session { received_this_turn: 0, ..base },
        Event::Tick => t == base,
        Event::Abort => false,
    }
}
}
macro_rules! verified {
    (fn initial($client:ident: bool) -> Session $start:block
     fn finished($x:ident: Session) -> bool $end:block
     fn transition($s:ident: Session, $now:ident: u64, $cur:ident: bool, $ok:ident: bool,
        $e:ident: Event) -> (Session, bool) $body:block) => {
        verus! {
            fn initial($client:bool) -> (r:Session)
                ensures well_formed(r), r.client == $client, !r.failed, r.completed == 0,
                    r.tx.next == 0, r.rx.next == 0, r.seen == 0,
                    r.tx.bytes == 0, r.rx.bytes == 0, r.tx.packets == 0, r.rx.packets == 0,
                    r.received_this_turn == 0,
            $start
            fn finished($x:Session) -> (r:bool) ensures r == done($x),
            $end
            fn transition($s:Session,$now:u64,$cur:bool,$ok:bool,$e:Event) -> (r:(Session,bool))
                requires well_formed($s),
                ensures well_formed(r.0), r.0.client == $s.client,
                    r.1 <==> (!$s.failed && !done($s) && $cur && $ok && permitted($s,$now,$e)),
                    r.1 ==> effect($s,r.0,$now,$e),
                    !r.1 && !done($s) ==> r.0.failed && r.0.held == 0,
                    ($s.failed || done($s)) ==> r.0 == $s,
            $body
        }
    };
}
controller!(verified);
fn main() {}

include!("../src/draft/record.rs");
macro_rules! prove_records {
    (fn preview($s:ident: Session,$now:ident: u64,$cur:ident: bool,$len:ident: u64,$close:ident: bool) -> Option<u64> $pre:block
     fn settle($t:ident: Session,$at:ident: u64,$send:ident: bool,$accepted:ident: bool,$exact:ident: bool,
               $auth:ident: bool,$end:ident: bool) -> (Session, bool, bool, bool) $post:block) => {
        verus! {
            fn preview($s:Session,$now:u64,$cur:bool,$len:u64,$close:bool) -> (r:Option<u64>)
                requires well_formed($s),
                ensures r.is_some() <==> (!$s.failed && !done($s) && $cur &&
                    permitted($s,$now,Event::Record{send:true,seq:$s.tx.next,len:$len,close:$close})),
                    r.is_some() ==> r == Some($s.tx.next) && $s.tx.next < 1048576,
            $pre

            fn settle($t:Session,$at:u64,$send:bool,$accepted:bool,$exact:bool,$auth:bool,$end:bool)
                -> (r:(Session,bool,bool,bool))
                requires well_formed($t),
                ensures well_formed(r.0),
                    r.1 <==> ($accepted && $exact && $auth && !$t.failed && !done($t)
                        && permitted($t,$at,Event::Drain($send))),
                    r.2 <==> (r.1 && !done(r.0)),
                    r.3 <==> (r.1 && !$send && !$end),
                    !r.1 ==> (r.0.failed || done(r.0)) && !r.2 && !r.3,
                    r.1 ==> r.0.tx.next == $t.tx.next && r.0.rx.next == $t.rx.next,
            $post
        }
    };
}
record_policy!(prove_records);

verus! {
    // Model one synchronous send, including the provider and write verdict.
    fn send_step(s:Session, now:u64, current:bool, len:u64, close:bool, sealed_and_written:bool)
        -> (out:(Session,bool))
        requires well_formed(s),
        ensures out.1 ==> sealed_and_written && current && out.0.tx.next == s.tx.next + 1
            && out.0.rx.next == s.rx.next && !done(out.0) && well_formed(out.0),
    {
        if let Some(seq) = preview(s,now,current,len,close) {
            let (t,ok) = transition(s,now,current,sealed_and_written,Event::Record{send:true,seq,len,close});
            let (u,_,retain,_) = settle(t,now,true,ok,true,sealed_and_written,close);
            (u,retain)
        } else { (s,false) }
    }
}
verus! {
    fn receive_step(s:Session, now:u64, current:bool, seq:u64, len:u64, close:bool,
                    authenticated:bool, exact:bool) -> (out:(Session,bool,bool))
        requires well_formed(s),
        ensures out.2 ==> authenticated && exact && current && !close &&
                    seq == s.rx.next && out.0.rx.next == seq + 1 && out.0.tx.next == s.tx.next,
                (!authenticated || !exact || !current || seq != s.rx.next) ==> !out.1 && !out.2,
                done(out.0) ==> !out.1,
    {
        let (t,ok) = transition(s,now,current,authenticated,Event::Record{send:false,seq,len,close});
        let (u,_,retain,release) = settle(t,now,false,ok,exact,authenticated,close);
        (u,retain,release)
    }
}

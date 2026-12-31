// Abstract control flow for FIXED-DRAFT.md. No cryptographic assumptions proved.
use vstd::prelude::*;
verus! {
struct State {
    completed: nat,
    failed: bool,
    sent_close: bool,
    got_close: bool,
    tx: nat,
    rx: nat,
}

enum Event {
    Flight { kind: nat, length: nat, sending: bool },
    Record { sending: bool, sequence: nat, length: nat, close: bool },
    Abort,
}

spec fn ready(s: State) -> bool {
    !s.failed && s.completed == 4 && !(s.sent_close && s.got_close)
}

spec fn stopped(s: State) -> State {
    State { failed: true, ..s }
}

// ok means a complete provider-validated read or successful full write.
// Abort includes timeout, partial EOF and cancellation. Outer drops are no-ops.
spec fn advance(s: State, client: bool, e: Event, current: bool, ok: bool) -> State {
    if s.failed || !current || !ok {
        stopped(s)
    } else {
        match e {
            Event::Abort => stopped(s),
            Event::Flight { kind, length, sending } => {
                if s.completed < 4 && kind == s.completed + 1
                    && sending == (client == (kind == 1 || kind == 3))
                    && length == (if kind == 1 { 1248nat } else if kind == 2 { 1152 } else { 32 }) {
                    State { completed: kind, ..s }
                } else { stopped(s) }
            },
            Event::Record { sending, sequence, length, close } => {
                if ready(s) && sequence == (if sending { s.tx } else { s.rx })
                    && !(if sending { s.sent_close } else { s.got_close })
                    && (if close { length == 0 && sequence < 1048576 }
                        else { 1 <= length <= 16384 && sequence < 1048575 }) {
                    if sending {
                        State { tx: s.tx + 1, sent_close: close, ..s }
                    } else {
                        State { rx: s.rx + 1, got_close: close, ..s }
                    }
                } else { stopped(s) }
            },
        }
    }
}

proof fn terminal(s: State, client: bool, e: Event, current: bool, ok: bool)
    requires s.failed || !current || !ok || e == Event::Abort
    ensures advance(s, client, e, current, ok) == stopped(s),
            !ready(advance(s, client, e, current, ok))
{}

proof fn ordered(s: State, client: bool, k: nat, n: nat, out: bool)
{
    let t = advance(s, client, Event::Flight { kind: k, length: n, sending: out }, true, true);
    assert(!t.failed ==> t.completed == s.completed + 1 && t.completed == k && k <= 4);
    assert(ready(t) ==> s.completed == 3 && k == 4 && n == 32 && out != client);
    assert(!t.failed && k == 3 ==> out == client && n == 32);
    assert(!t.failed && k == 2 ==> out != client && n == 1152);
    assert(!t.failed && k == 1 ==> out == client && n == 1248);
}

proof fn records(s: State, client: bool, out: bool, seq: nat, n: nat, close: bool)
{
    let t = advance(s, client, Event::Record { sending: out, sequence: seq, length: n, close }, true, true);
    assert(!t.failed ==> ready(s) && seq < 1048576 && (close == (n == 0)));
    assert(!t.failed && !close ==> seq < 1048575 && 1 <= n <= 16384);
    assert(!t.failed && out ==> !s.sent_close && seq == s.tx && t.tx == seq + 1
        && t.rx == s.rx && t.sent_close == close && t.got_close == s.got_close);
    assert(!t.failed && !out ==> !s.got_close && seq == s.rx && t.rx == seq + 1
        && t.tx == s.tx && t.got_close == close && t.sent_close == s.sent_close);
}

proof fn successful_path(client: bool) {
    let s = State { completed: 0, failed: false, sent_close: false, got_close: false, tx: 0, rx: 0 };
    let a = advance(s, client, Event::Flight { kind: 1, length: 1248, sending: client }, true, true);
    let b = advance(a, client, Event::Flight { kind: 2, length: 1152, sending: !client }, true, true);
    let c = advance(b, client, Event::Flight { kind: 3, length: 32, sending: client }, true, true);
    let d = advance(c, client, Event::Flight { kind: 4, length: 32, sending: !client }, true, true);
    assert(!ready(s) && !ready(a) && !ready(b) && !ready(c) && ready(d));
    let f = advance(d, client, Event::Record { sending: true, sequence: 0, length: 0, close: true }, true, true);
    let g = advance(f, client, Event::Record { sending: false, sequence: 0, length: 0, close: true }, true, true);
    assert(!g.failed && g.sent_close && g.got_close && !ready(g));
}
}
fn main() {}

// Shared by Verus and the synchronous encrypted record experiment.
// The caller takes the keys before preview and restores them only on retain.
macro_rules! record_policy {
    ($emit:ident) => {
        $emit! {
            fn preview(s: Session, now: u64, current: bool, len: u64, close: bool) -> Option<u64> {
                let seq = s.tx.next;
                let (_, allowed) = transition(s, now, current, true,
                    Event::Record { send: true, seq, len, close });
                if allowed { Some(seq) } else { None }
            }

            // State after the wire operation. Return state, success, keep keys,
            // release data. Failed operations never publish partial output.
            fn settle(s: Session, now: u64, send: bool, accepted: bool, exact: bool,
                      authenticated: bool, close: bool) -> (Session, bool, bool, bool) {
                if !accepted || !exact || !authenticated {
                    let (dead, _) = transition(s, now, true, false, Event::Abort);
                    return (dead, false, false, false);
                }
                let (next, ok) = transition(s, now, true, true, Event::Drain(send));
                (next, ok, ok && !finished(next), ok && !send && !close)
            }
        }
    };
}

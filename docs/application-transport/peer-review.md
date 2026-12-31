# Draft 1 and ordered delivery, first integration review

Scope is the [independent peers](providers/src/handshake/network/owned/peers.rs),
[Draft 1](../../crates/connect/FIXED-DRAFT-1.md) and the
[ordered library](providers/transport/README.md). This is a source and
test review of a synthetic single-grant experiment. Deployment stays
deferred until at least Ruix 1.0. Independent protocol review remains open.

## Boundary checks

| Boundary | Evidence | Remaining work |
| --- | --- | --- |
| Opening to admission | [admit](providers/src/handshake/second.rs) checks both lengths, fixed headers, tags and M1 prefix before commit. The peer calls it before encapsulation or reply. Tests cover rejected pairs and restart replay. | Each independent server starts with scratch storage. Exercise real owner restart and an independent freshness witness. The ordered two-read fixture cannot handle partial openings for multiple users. |
| Admission to traffic | Setup limits response bytes, checks the opposite Finished and returns traffic state after the exchange. The independent Draft 1 vector matched. | The elapsed-time check at setup completion cannot enforce deadlines before each operation. Exercise delayed operations and revocation between admission, confirmation and dispatch. |
| Datagram to transport | [Direction](providers/src/handshake/network/owned/session.rs) separates roles and reserves opening numbers. [authenticate](providers/src/handshake/network.rs) checks prefix, tag, shape predicate and replay tracking before handing off bytes. | The envelope key derives from the installation secret and context. ACKs and receipts depend on that authentication alone. Review session binding for post-confirmation controls independently of record confidentiality. |
| Delivery to records | The receiver emits contiguous chunks. Only a successful record open counts toward delivery. Retries retain original encrypted bytes and get a new outer number. | A transport ACK denotes chunk receipt. Applications still need their own operation completion semantics. The harness assumes fixed-size records and uses assertions for synthetic content. |
| Stream to close | Both sides exchange authenticated closes. A remembered digest allows duplicate receipts after traffic keys retire. The producer drains pending bytes and ACKs before closing. | The provider still owns control bytes, digest comparison and the consumer state. Test expiry and revocation during linger and under simultaneous cancellation. |

## Changes and checks

The peer previously supplied an unconditional payload predicate. It now
checks expected flight lengths or role-specific frame kinds and sizes
before committing replay state. The regression presents the same authenticated
packet to the wrong and correct role predicates and then repeats it.
Only the middle delivery succeeds. This check covers structural validity.
The record and stream layers still enforce their own state transitions.

Data supersedes a request timer only once the contiguous receive base
advances. The consumer checks the expected record count or cancellation
boundary before acknowledging the first close. The [lifecycle code](providers/transport/src/lifecycle.rs)
checks the five-second deadline before accepting a final control, preserves
the 1.1-second linger deadline across duplicates and bounds control sends
to four. Expiry of the retry budget can end the session earlier.

Run these in providers, with Linux namespaces and netem for the last command.

```sh
cargo test --locked -p ruix-transport
cargo test --workspace --release --locked --features integrated
cargo run --locked --release --features aws,crux --example reference -- draft1 | cmp - draft1.txt
PEERS_CONTROLLER=adaptive PEERS_RECOVERY=guarded python3 peers.py
```

All ten [peer cases](providers/guarded-peer-results.txt) completed, including
a lost final receipt, delayed request duplication and a lost cancellation.
The ordered Verus harness checks 37 items including the growth bound.
It covers shared decision functions. The clock wrapper, socket loop and
composition with cryptography still rely on tests and caller assumptions.

## Priorities before integration

1. Replace the constant current-grant verdict with a controllable grant
   source in the lab. Test revocation while bytes are queued and at each
   control transition. Verify terminal cleanup and silence.
2. Test server restart across processes with retained state and a separately
   managed freshness witness. Rehearse uncertain writes and recovery.
3. Review authenticated control binding and the hybrid exchange independently.
   Measure aggregate memory, scheduling and response budgets across sessions.
   Loopback completion alone cannot establish public endpoint behavior.

The [follow-up](review-evidence.md) records the live grant owner, separate
witness path, process restart tests and independent packet vector. See the
[review brief](crypto-review.md) for the current scope and residual assumptions.

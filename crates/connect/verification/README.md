# Verifying grant changes

Run from the repository root with [Verus 0.2026.12.27.fb52791](https://github.com/verus-lang/verus/releases/tag/release%2F0.2026.12.27.fb52791)
and its matching Rust 1.100.1 toolchain. This is a separate development
check. The library and Android clients have no verifier dependency.

```sh
verus crates/connect/verification/grants.rs
cargo test --locked -p ruix-connect --test lifecycle
```

The Linux x86-64 release zip used here had SHA-256
`5ba9497f2f90cf652b3aced4b5cb259cac6345b69f47c4c704c6a8702e78ac75`.
Verus reports eight verified items and zero errors. For a negative control,
allowing `Event::Commit` unconditionally in a temporary copy of the model
made `no_commits_after_ack` fail (seven verified, one error). In the original
five-item run, making every grant insert token zero caused three failures.

## What the proof means

In [the model](grants.rs), every grant issues a fresh logical token.
Replacement, revocation and global invalidation retire an existing token.
Changes to a different installation preserve its neighbors. By induction
over every finite sequence of later changes, a retired token cannot become
current again, even if the same installation is re-enrolled.

In [the implementation](../src/registry.rs) each token represents a distinct
Tokio watch channel. Rotation inserts a fresh installation and retires the old
one under one write lock. The model allows more changes, including reissuing
the same ID. The rotation lemma describes the final map.

The drain proof assumes that subscribing requires a current token and that
each commit belongs to an attempt holding a receiver. The registry subscribes
under the read lock and retains that receiver while serving. Removal moves
the sender to the administrator, who signals cancellation and waits for the
last receiver to drop. The proof deliberately permits commits during that
interval. Once the token is retired and there are no holders, induction over
later events shows that the commit count cannot increase. Detached work
violates this assumption. Eventual cancellation is a separate liveness question.

The proof does not cover executable Rust, Tokio scheduling, service matching,
TLS, network silence, randomness, erasure or persistent policy rollback.
Keep integration tests for the actual cancellation and dispatch paths.

## Where to use Verus next

- Extend the executable decision to cover the full admission path. Isolate it
  from I/O. Verify that no reply or backend dispatch is authorized before the
  required checks pass, including malformed input and resource exhaustion.
  Check actual packet behavior separately.
- When the wire format stabilizes, verify bounds and overflow handling in
  the parser and any replay window. When persistence arrives, model monotonic
  policy versions and restart behavior including stale snapshots.
- For executable proofs, share a small synchronous Rust policy module with
  the verifier. Keep cryptographic primitives, OS calls and the async runtime
  behind explicit contracts. Add a pinned CI check once that boundary settles.
- Later ruix candidates include preserving every reachable store object during
  collection, profile generation selection and service dependency ordering.
  Begin with a deterministic decision that can be checked independently of
  filesystem effects.

See the [Verus guide](https://verus-lang.github.io/verus/guide/) for the
distinction between executable code, specifications and proofs.

## Executable first-record decision

Run both checks from the repository root.

```sh
verus crates/connect/verification/admission.rs
cargo test --locked -p ruix-connect --features private-tls --lib
```

[The proof](admission.rs) and [the in-memory test](../src/private_tls/admission.rs)
expand the same [Rust function](../src/private_tls/decision.rs). The proof
wrapper adds postconditions. For every input, the stored counter never
decreases. It increases exactly when authentication succeeded, the record
has 1 to 4096 bytes and the incoming counter is strictly newer. On acceptance
the new value equals the incoming counter. Verus verified this function.
Removing the authentication check in a temporary copy failed verification.

The caller treats an increase as admission and serializes updates with a
mutex. That integration, the source of the authentication result, current
grant lookup, cancellation, TLS and output behavior are outside this proof.
The test races duplicates and checks the maximum counter without wrapping.
A strict counter can discard reordered requests. It cannot distinguish a
first delivery from a captured copy that arrives first. Resetting state with
the same key could admit old records. Do not deploy this prototype.

## Fixed controller

Run `verus crates/connect/verification/fixed.rs` and
`cargo test --locked -p ruix-connect fixed::`. Three obligations check the
[shared functions](../src/fixed/decision.rs) for exact single-step progression
or terminal rejection, confirmed record bounds and rejection after a failed
event followed by a late completion. Rust tests exercise both roles, every
flight byte and direction, stale grants, abort and size boundaries.
The proof assumes the caller supplies correct role, grant currency and
verification results. It excludes the wrapper, cryptography and I/O.

## Datagram checks

Run `verus crates/connect/verification/frame.rs` and
`cargo test --locked -p ruix-connect --features private-tls fixed::frame`.
Verus checks the shared length predicate and acceptance decision, duplicate
rejection for a recorded slot and distinct slot indices within the live
window. It assumes correct tag and binding results and slot selection. It
does not prove the parser, array updates, HMAC, session persistence or
controller integration. Rust tests compare updates against a set model,
check a Python-generated vector and exercise truncation, every single-byte
position, correctly tagged foreign headers, rejection without state changes,
and exhaustion. The reference vector checks encoding and HMAC only.

## Independent draft model

Run `verus crates/connect/verification/draft.rs` from the repository root.
The [model](draft.rs) checks both roles of the [draft](../FIXED-DRAFT.md).
Four proofs cover terminal failure, ordered messages and exact body sizes,
record sequencing and half-close, and a successful four-flight path through
bilateral close. Record number 1,048,575 is reserved for close. The model
assumes a fixed role, current-grant oracle and trusted complete provider
events. A caller must deliver cancellation and timeout as aborts.
Unauthenticated datagrams do not enter the model. This abstract model excludes wire
parsing, cryptographic properties, erasure, durable storage, time or byte
budgets, or correspondence with an implementation.

## Executable draft limits

Run `verus crates/connect/verification/limits.rs` and
`cargo test -p ruix-connect draft::`. The [test controller](../src/draft/mod.rs)
consumes synthetic completed events. The six [decision functions](../src/draft/limits.rs)
share bodies between Rust and Verus. Their contracts check the admission
snapshot, ordered flight roles and lengths, timeout boundaries, record
and byte ceilings, queue and buffer space, and packet counts. Three
additional checks cover monotone expiry with unchanged progress, safe
record charges including the 27-byte header and tag overhead, and room
for a close at the record and plaintext ceilings. Closing can still be
blocked by other limits.

The controller takes elapsed milliseconds from the start of admission.
It rejects regression and expires at the exact deadline. The initial
10-second budget includes all four flights. After confirmation, only a
complete record advances the 60-second idle clock. First close starts a
fixed five-second deadline for both halves and queued drains. The one-hour
limit always applies. A driver must supply ticks during silence, yield
after 64 received packets and signal a new turn. Attempted overflow,
revocation, abort or invalid provider event retires the session and clears
the accounting queues. A completed bilateral close with empty queues stays
terminal. Rejected unauthenticated input never enters this controller.

A successful predicate check assumes accurate counters. The proofs do
not establish atomic grant reservation, real memory use, clock delivery,
correct calling order, or equivalence of the full Rust controller and the
abstract model. Queue counters reserve a full 16,411-byte slot per record. The controller is compiled
only for unit tests, independently of private TLS.

## Executable controller transitions

Run `verus crates/connect/verification/controller.rs`. The [transition](../src/draft/transition.rs)
is compiled by Rust tests and checked directly in [Verus](controller.rs).
Starting from the verified initializer, every step preserves the session
invariant. The contract states necessary and sufficient conditions for
acceptance and checks the next state of every accepted event, including
the untouched direction, first-close deadline, queue drains, turn resets
and clock ticks. Rejection retires a live session with zero reserved
bytes. Both terminal states are absorbing. Each direction permits eight
queued messages, so the maximum reservation is 262,576 bytes. The 1 MiB
cap also has to cover other protocol buffers in any future implementation.

The [record policy](../src/draft/record.rs) shares the executable preview
and settlement functions with the provider fixture. Preview yields exactly
the next permitted send sequence. Settlement drains a successful operation,
permits key retention only on live success and releases data only for an
accepted, complete, authenticated non-close receive. Two additional Verus
functions compose these decisions with the transition on a synchronous send
and receive. Retaining keys after a send implies exactly one increment of
the sending sequence. Release on receive implies the expected sequence,
a current grant, successful authentication and exact consumption. These
functions model the provider and wire results as booleans. Verus does
not inspect the provider, allocation, key drops or the Rust call sites.
The fuzz driver also checks preview and settlement on parsed records.

The 16 verified functions include six guards already checked by the limits
suite. This specification independently states the execution rules. It
does not prove refinement against the earlier abstract model. Rust's
assignment wrapper, I/O, parser, clock, grant oracle and provider verdict
are outside this proof. The synthetic controller is copyable and must
never be used as a production session or hold real key material.

## Wire headers and fuzzing

Run `verus crates/connect/verification/wire.rs`. The [eight checks](wire.rs)
use the [same functions](../src/draft/wire/codec.rs) as the test reader
and writer. They cover all kind and size combinations, the 16,384-byte
body bound, the 16,411-byte frame bound, big-endian length and sequence
arithmetic, prefix round trips in both directions and recovery of every
encoded u64 counter. The I/O calls, buffer contents, provider verdicts
and composition of framing with the session transition are tested outside
the proof. No byte conversion axioms were added.

Run `cargo test -p ruix-connect draft::wire` for deterministic coverage,
including 1,792 generated inputs. Run
`bash docs/application-transport/fuzz/run.sh 1000000` on Linux for
[coverage-guided testing](../../../docs/application-transport/fuzz/run.sh).
The isolated workspace compiles the same test modules with overflow
checks and LLVM coverage, using libFuzzer without a memory sanitizer.
It needs a C++ compiler and Rust with the indicated LLVM passes. CI
runs 50,000 iterations. The weekly lockfile scan includes the fuzz crate.

The first byte picks a reachable session stage, role and provider verdict.
The remaining bytes exercise raw reads, exact reserialization of the
consumed prefix, peer sending and failure handling. The same input also
drives up to 128 synthetic controller events, checking queue accounting,
terminal behavior and limits. Seven seeds cover all message kinds and
the largest record. The final local run completed 1,000,000 iterations
without a failure. Coverage and runtime vary with compiler and accumulated
corpus. Preserve failures from `docs/application-transport/fuzz/target/failures`
and replay with `docs/application-transport/fuzz/target/release/draft-fuzz FILE`
before adding a regression test. A clean run does not establish absence
of bugs or authenticate any message.

## Datagram and persistence decisions

Run `verus crates/connect/verification/datagrams.rs`. The 14 verified
functions include six from the existing frame suite. Five shared
[decisions](../../../docs/application-transport/providers/src/handshake/policy.rs)
cover exact fragment shape and index bounds, one replay slot and high
water mark, checked reply credit, local/witness equality and strict floor
advancement. Three composition checks reject a repeated packet, conserve
pre-confirmation credit on spend and model restart after witness-first
persistence. The last assumes the local update cannot persist first.
The verifier assumes correct caller inputs, slot selection and provider
results. It does not verify the complete reassembly loop, filesystem,
TPM, Keystore, carrier or freshness of the witness itself.

Run `verus crates/connect/verification/freshness.rs` for draft 1 ledger
eligibility and abstract replay checks. See [proof scope](../FIXED-DRAFT-1.md#checks).
The ordered checks cover up to 64 slots, selective ACK range bounds,
pacing interval bounds and the window reduction on congestion.

The ordered file also checks control delivery and retry eligibility used by
the [independent peers](../../../docs/application-transport/peers.md). Once
a control is marked delivered, an exact match may repeat the receipt and
a mismatch is rejected. The retry decision stays closed as elapsed time
and attempt count advance. The proof assumes accurate delivery state,
matching and time inputs. It does not verify the sockets or event loop.

The ordered proofs also cover the [experimental controller](../../../docs/application-transport/congestion.md).
They bound the next window, check that stable delay allows growth after
a cut and that a second gap in the same flight avoids a second reduction.
The shutdown decision requires drained queues before starting a close
and prevents reopening after peer closure. The caller supplies timing,
recovery boundaries and drain state. These proofs establish neither
fairness nor liveness.

The ordered harness imports the policy directly from the isolated
[transport library](../../../docs/application-transport/providers/transport).
The additional checks exclude immediate repeated fast repair, exclude
repair of reported receipts, require three later receipts for a non-head
gap and bound post-loss growth. They assume accurate receipt counts and
retry state. The reverse scan, time sampling and network fairness remain
outside the proofs.

## Combined authority

Run `verus crates/connect/verification/authority.rs` from the repository
root. The pinned verifier reported six verified items and zero errors.
The [model](authority.rs) follows a single grant lineage. A policy head
stands for an authenticated revision and digest. A change elsewhere
advances that head without clearing the local generation's consumed set.
Higher generations have fresh credentials. A revoked lineage stays retired.

The model allows a commit to persist even when its acknowledgement is
lost. It checks the admission preconditions, bounded growth, monotone
history within a generation, rejection of a spent ID across arbitrary
later events and refusal of a pre-revocation snapshot. In a temporary
negative control, replacing the spent set with an empty set on restore
failed the history assertion.

The model assumes a serialized owner, atomic independent witness storage,
exact head comparison and trustworthy authentication results. It does not
prove Rust or database correctness, network partitions, disk durability,
concurrent remote ownership, liveness or protection if the witness itself
rolls back. The [integration tests](../../../docs/application-transport/providers/src/handshake/freshness/authority.rs)
exercise the concrete transaction boundaries. Run
`cargo test --locked --release --features rust freshness::authority`
inside `docs/application-transport/providers`.

## Executable reservation and CI

The SurrealKV worker uses the same `reserve_count` body as the freshness
proof. It refuses duplicates and exhausted quotas and otherwise returns
exactly the next count without overflow. Verus trusts the supplied lookup
results. The database transaction and its persistence are outside this
proof. The [roadmap](../../../docs/application-transport/roadmap.md)
defines how to close the gaps between the individual contracts.

CI runs each top-level Rust file in this directory with the pinned verifier.
To reproduce with the matching toolchain installed, run from the root

```sh
for proof in crates/connect/verification/*.rs; do verus "$proof" || exit 1; done
```

## Single-request delivery

Run `verus crates/connect/verification/freshness.rs`. The two-host
[echo fixture](../../../docs/application-transport/providers/src/handshake/freshness/authority/two_host.rs)
and Verus share `step`. The `trace` harness proves that a finite history
ends in preliminary approval exactly when it consists of three successful events in
order, reservation, confirmation and checked delivery. An error, cancellation
reported as failure, duplicate or out-of-order event makes dispatch
unreachable for that session. A fourth event cannot approve again.
Removing the success guard in a temporary copy failed the postcondition.

The `delivery` harness composes the worker's `reserve_count` with these
transitions. It requires an unseen ID below quota, authentication, a
matching policy, durable acknowledgement, mutual confirmation, a valid
record and a final current-policy observation. This is conditional on all
inputs referring to one request. Verus does not yet establish that the
driver supplies those facts, that cancellation always reaches the gate,
or that policy stays current between the reply and backend execution.
The driver proof below checks how the gateway uses those observations.
The registry and transport still need implementation refinement proofs.

### Ownership and recovery

The witness and verifier share `claim_epoch`. An exact predecessor permits
one increment, overflow refuses the claim and the same predecessor cannot
win twice. `recovered_owner` checks arbitrary sequences of attempted
handoffs after a successful transfer. Each step uses the actual persistence
outcome, independently of reply delivery. The proof assumes recovery reads
the latest persisted epoch and that only the administrator requests claims.

The split gateway and verifier share `complete`. Preliminary approval
requires a live request and a matching observed owner. An old approval
can still arrive after transfer. The backend permit closes this gap
for the single-request fixture.

### Asynchronous dispatch and drain

The [worker](../../../docs/application-transport/providers/src/handshake/freshness/authority/dispatch.rs)
and [gateway](../../../docs/application-transport/providers/src/handshake/freshness/authority/two_host/flights.rs)
share executable transition bodies with Verus. Run
`verus crates/connect/verification/freshness.rs` from the repository root.

- `driver_history` follows `drive` from initial reservation through mutual
  confirmation, policy check, cancellation, permit delivery, dispatch,
  completion and release acknowledgement. Arbitrary finite event sequences
  include failures, duplicate replies and wrong owner observations.
  Dispatch occurs at most once. A permit arriving after cancellation
  allows release without backend execution.
- `two_grant_history` follows `lanes` for two distinct grants. A holder
  cannot evict its peer. Releasing or reaping one holder during a drain
  keeps the drain active until the other holder finishes. Only an empty
  set of holders permits administrative acknowledgement.
- `fenced_driver` composes the gateway path and the witness transitions.
  Permit issuance and receipt are separate events. A second grant may
  acquire or release concurrently. Retirement cannot be acknowledged
  while either grant holds a permit. A confirmed worker exit prevents
  any later backend start by that worker.
- `asynchronous_dispatch` retains the earlier one-grant proof of the
  lower-level `drain` and `permit` decisions.

For a negative control, changing both the body and contract of `lanes`
in a temporary copy to report a completed drain after only one of two
releases failed invariants in both `two_grant_history` and `fenced_driver`.

These are safety proofs of the executable decision core. They assume
correct event delivery and matching to the actual reservation, truthful
process supervision and backend completion, durable transactions and
authenticated inputs. The proofs do not cover the surrounding Rust I/O,
scheduling, database implementation, live Registry handler or stream
reassembly end to end. Lost replies can leave a permit held indefinitely
when no trusted exit evidence is available. See the [physical trials](../../../docs/application-transport/roadmap.md#physical-trials-1-january-2027).

### Control replies, storage and receiver queues

Run the `freshness.rs` and `ordered.rs` harnesses from the repository root.
The decisions below are shared with the isolated executable fixtures.

- `accept_reply` and `reply_history` check a contiguous sequence of
  completions for a single owner. Duplicate numbers and wraparound fail.
  A mismatched response terminates that exchange. The physical trial also
  injects a stale response before dispatch.
- `packed_end` validates the phase, count and operation tag before
  indexing up to eight packed 72-byte keys. `packed_ranges` proves that
  accepted insertions and removals stay within the key region. Reopening
  now checks the spent marker for each active holder. A storage regression
  test replaces this marker with a fresh reservation and checks refusal.
- `capacity_history` proves the eight-holder bound and the relationship
  between active count and phase across arbitrary lane events. The
  two-grant model additionally tracks identities. The eight-holder proof
  trusts the store to match keys and maintain the packed array.
- `durable_fence` checks the shared `transfer` and `effect` decisions.
  After a permitted transfer, a delayed old caller and a new caller
  presenting old queued work both fail. Committed jobs cannot execute
  again. Removing the stored-owner comparison from the implementation
  and contract in a temporary copy failed this proof. The controller
  supplies the pending and exclusive-application predicates. Receipt
  authenticity, serialization and durable writes remain assumptions.
- `recover_owner` and `replacement` check an exclusive replacement, a
  matching epoch, a pending transfer and one exact remaining permit. With
  atomic persistence, a lost reply cannot make the same transfer advance
  twice. Removing exclusivity from both the implementation and its contract
  in a temporary copy failed the replacement proof.
- `Receiver::try_data` retains sequence tags and calls `ring_index`,
  `release` and `report_slot`. The proof checks that distinct live
  sequences in a 64-entry window cannot alias and a stale tag permits
  neither payload release nor selective acknowledgement. Tests cover
  wrapped indices, the final sequence and callback failure.

The proof boundary includes trusted lock observations, parsing, actual
database commits, ring storage and callback effects. The verifier does
not execute SSH, the kernel, SurrealKV or the Rust thread scheduler.

### Selah dispatch

The freshness harness composes `drive` with the executable
`application_step` used by the [private pilot](../../../docs/application-transport/selah.md).
For an arbitrary sequence of requests the first refusal ends processing.
An allowed operation requires admission, confirmation, matching ownership,
a current policy check, a permit, a positive per-operation reply and the
Selah selector. Only the next range or the final progress operation can
run. The proof trusts the inputs to these decisions. In particular, the
RPC parser supplies the owner check, the witness supplies the permit and
the implementation must stop on errors. Verus does not establish SSH
authentication, storage behavior, Selah commits or refinement of the
complete asynchronous driver.

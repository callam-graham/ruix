# Ruix Connect Draft 1 security audit

**30 December 2026 · Decision — continue isolated research only.** Keep the
WireGuard plan for homelab access. Do not expose Connect to the Internet,
provision real family credentials or freeze the wire version on this evidence.

Reviewed `ruix-connect/draft-1-review` at
`4db8621ec949fdca33846c996dda83c84e3f937c`, which contains upstream main
`6a7c7eae716cd4df11526c8438fe0eb26cab9518`. Paths below refer to
[crates/connect](../../crates/connect) at that revision.

## Follow-up on the review branch

The findings below describe the pinned revision. The following changes
address the crate-level requirements. Deployment remains deferred.

- **RC-01** — Guarded stream I/O checks cancellation on each poll. Successful
  retirement waits for tracked work to drop. [Lifecycle tests](../../crates/connect/tests/lifecycle.rs)
  cover same-poll writes, backpressure, pending handshakes and simultaneous
  invalidation. The [Verus model](../../crates/connect/verification/grants.rs)
  checks that commits stop after acknowledgement under its subscription
  assumptions. Backend work must stay inside the handler.
- **RC-02** — [Policy and registry](../../crates/connect/src/registry.rs)
  separate insertion from rotation, reject ID and key reuse, and check
  restored policy against an independent head. [Recovery tests](../../crates/connect/tests/policy.rs)
  use an in-memory witness. Production storage, exclusive ownership,
  monitoring and coordination with the provider replay ledger remain open.
- **RC-03** — Bounded adapter admission precedes per-grant and global
  reservation. Tests cover a second attempt, 32 occupied slots, rejection
  at capacity and permit recovery. A future public adapter must implement
  the authenticated admission contract.
- **RC-04** — Admission and the handshake share one deadline. The
  [stream wrapper](../../crates/connect/src/stream.rs) and registry enforce
  idle, close and lifetime deadlines. Paused-time tests cover silent and
  continuously active sessions. Suspend and physical-device testing remain open.

The updated suite passed 34 default tests and 46 with private TLS, counting
documentation tests. The [60 isolated captures](udp.md) passed separately.
Verus reported 8 verified items for grants, 1 for admission, 9 for limits,
16 for the controller and 8 for wire framing, with no errors.

## Scope and method

This is a defensive source and contract review of the application crate,
with locked builds, lifecycle tests, and an isolated comparison experiment.
It assumes trustworthy in-person provisioning, administration, gateway,
adapter and backend code. Networks and enrolled clients are untrusted.
The assets are per-device and per-service authority, availability for
other family members, and reliable withdrawal of access. The gateway
sees plaintext. Each application must still enforce object permissions.

I traced credential creation, grant changes, admission, dispatch,
cancellation and resource ownership against [SPEC](../../crates/connect/SPEC.md),
[the base profile](../../crates/connect/FIXED-DRAFT.md) and
[Draft 1](../../crates/connect/FIXED-DRAFT-1.md), giving Draft 1 precedence.
The review uses random session IDs and a durable server set. The earlier
client counter is outside the target.

The default library exposes a generic adapter API. The optional TLS pair
uses in-memory streams. The fixed and draft controllers are gated by
`cfg(test)` in `src/lib.rs:62–71`. The [separate provider](providers/)
imports selected sources and owns the actual exchange. The crate has no
public Draft 1 listener. This report does not establish a remotely
exploitable defect or certify the protocol. It excludes cryptanalysis,
provider internals, dependency advisory coverage, production storage,
physical devices and router behavior. The [independent protocol review](crypto-review.md)
remains open. I did not rerun Verus or produce a new formal proof.

## Findings and acceptance criteria

Ratings describe consequences **if the current API were used as the gateway
without additional controls**. High means access could outlive authority
or be assigned to the wrong principal. Medium means service availability
or bounded operation depends on additional controls. These are deployment
priorities, not CVSS scores. Some limitations are expressly documented.

### RC-01 · High · Revocation is cooperative

**Evidence.** `src/registry.rs:62–77,89–110` removes the entry and drops the
watch sender. Biased selection checks cancellation before polling the
handshake and handler. A running handler receives a raw mutable stream.
There is no grant check at each write or backend enqueue. A poll already
in progress can continue through immediately ready operations. Returning
from revoke does not acknowledge that the handler or queued work stopped.
See [Tokio selection semantics](https://docs.rs/tokio/1.54.1/tokio/macro.select.html).
The synchronous fixture also takes currency and time from its caller
(`src/draft/wire.rs:129–167`).

**Impact.** After a lost phone is revoked, the administrator lacks a precise
point after which no new work for that phone can be committed. The existing
tests show cancellation of waiting work. The [grant proof](../../crates/connect/verification/grants.rs)
models token retirement, without scheduling or I/O.

**Close when** a single owner serializes revocation with dispatch and queue
commit, invalidates queued work and acknowledges completion. Carry a grant
generation through backend calls. Test revocation at handshake completion,
during ready I/O, with buffered output and under backpressure. Assert zero
new commits after acknowledgement and continued operation for another grant.
Exclude effects already committed before the agreed boundary.

### RC-02 · High · Policy identity and freshness rely on the caller

**Evidence.** `src/lib.rs:16–42` stores installation, service and secret.
`src/registry.rs:44–65` inserts or replaces by installation alone.
`tests/lifecycle.rs:115–139` replaces Alice with Bob using the same fixture
credential and tests cancellation of the old attempt. The API permits this
deliberately. A new watch channel distinguishes running tasks but does
not distinguish two holders of identical credentials. The enrollment view
in `src/adapter.rs:11–23` has no server ID or persistent grant generation.
Invalidation clears the map. A subsequent policy load is trusted.

**Impact.** An administrative import that accidentally reuses an installation
and secret for another user can assign the new identity to the old device on
a fresh connection. Restoring stale policy can also restore withdrawn access.
Both require a provisioning or recovery error. Neither implies an enrolled
client can edit the registry. The [research witness](rollback.md) shares a
rollback domain with the lab state.

**Close when** the policy loader validates the entire snapshot before
publishing it, rejects duplicate IDs, validates canonical service names
(1–64 UTF-8 bytes without NUL), and binds server and generation. Separate
initial insert from explicit rotation. Require a fresh ID and secret and a
higher generation for reprovisioning. Keep policy and consumed session IDs
consistent with an independently current authority outside system rollback.
Fail closed on missing or uncertain state. Test stale and partial restores,
duplicate imports, interrupted rotation and a fresh connection with retired
credentials. Confirm the unrelated laptop still works.

### RC-03 · Medium · Global capacity does not enforce per-grant ownership

**Evidence.** `src/registry.rs:37–41,89–105` uses one configurable semaphore.
The registry checks the selector before acquiring a slot and calls the
adapter afterward. `tests/lifecycle.rs:171–176` explicitly opens two phone
streams. `src/draft/limits.rs:37–41` checks one per grant and 32 total only
from supplied counts. That predicate neither reserves capacity nor runs in
the default registry.

**Impact.** One installation can occupy multiple slots and leave unrelated
users waiting for availability. The current API alone also gives no evidence
that authenticated admission precedes reservation of scarce handshake slots.

**Close when** the gateway authenticates the bounded opening before allocating
session resources, reserves per-grant and global capacity atomically and
releases both on every terminal path. Test simultaneous opens, occupancy at
31 and 32, cancellation, failed handshakes and recovery for another grant.
Keep the generic multi-stream test if the profile-specific owner enforces
the stricter rule separately.

### RC-04 · Medium · Deadlines lack end-to-end enforcement

**Evidence.** `src/adapter.rs:44–56` wraps establishment in a ten-second
[Tokio timeout](https://docs.rs/tokio/1.54.1/tokio/time/fn.timeout.html).
It cannot preempt non-yielding work. Prior admission time is outside this
wrapper. The handler holds its permit until it finishes or is cancelled.
`src/draft/limits.rs:5–13` checks deadlines on supplied events. It cannot
wake an idle connection independently.

**Impact.** A stalled stream can retain capacity indefinitely unless the
adapter or application independently provides deadlines. Passing the
pending-handshake test establishes only that specific timeout.

**Close when** one monotonic deadline covers admission through confirmation.
Drive expiration independently of packet arrival and enforce the proposed
60-second idle, five-second close and one-hour lifetime limits. Test a
silent peer, stalled backend, delayed scheduling and suspend/resume. Verify
that timeout clears queued work and releases capacity.

## Controls supported by evidence

- The registry starts empty, matches service exactly, derives user locally,
  and rejects unknown selectors before calling the adapter. Refusal does
  not call the handler. Replacement creates a distinct cancellation channel.
- Credential storage uses Zeroizing and avoids Debug and Clone. The trusted
  adapter receives the raw secret and supplies the success decision.
  Keep adapter construction inside trusted gateway code. Erasure of all
  copies and authentication by third-party implementations remain unverified.
- Controller tests cover sequence and size bounds, terminal states and
  deadline arithmetic. These tests exercise supplied events and verdicts.
  They do not establish end-to-end enforcement by a network driver.

## Reproduction and results

From the reviewed repository root on Linux with rustc 1.99.0, Tokio 1.54.1
and OpenSSL 3.5.7, using synthetic credentials only.

```sh
cargo test --locked -p ruix-connect
cargo test --locked -p ruix-connect --features private-tls
cargo clippy --locked -p ruix-connect --all-targets --all-features -- -D warnings
cargo fmt -p ruix-connect -- --check
python3 docs/application-transport/lab/udp.py
```

Default tests passed 15 unit, 5 lifecycle and 1 documentation test. With
private TLS enabled, 24 unit, 5 lifecycle, 3 TLS integration and 1 documentation
test passed. Counts overlap. Clippy and formatting passed. The one ignored
UDP test ran separately through the namespace harness. All 60 captures passed
across IPv4 and IPv6 and three MTUs. Rejected cases produced no server UDP
reply. Closed-port controls produced ICMP. The valid TLS comparison used
1,555-byte and 1,313-byte payloads and fragmented at smaller MTUs. This
cannot demonstrate Draft 1's 1,200-byte bound or public network silence.

## Release decision

Resolve RC-01 and RC-02 before connecting an application to real accounts.
Resolve RC-03 and RC-04 before a shared network pilot. Require an independent
assessment of the actual provider, durable recovery drills, and end-to-end
tests on the intended router and devices before reconsidering exposure.
The benefit worth retaining is one revocable service grant per installation.
The application still needs authorization tests showing that a Selah grant
cannot select another backend or access another user's content.

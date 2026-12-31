# Ruix Connect roadmap after Draft 1

31 December 2026 · Research only. Use synthetic credentials and disposable
data. Deployment still requires Ruix 1.0 or later and a separate decision.
Keep existing administrative access available throughout testing.

## Primary security objective before Ruix 1.0

Pursue end-to-end Verus verification of the executable Connect security
decisions, from receipt of an opening through final delivery, cancellation
and restart. Hardware trials support this objective by testing assumptions.
They cannot substitute for the proof. Track progress by which executable
paths are covered and which assumptions remain, never by proof count alone.

The target theorem is that every backend dispatch and enqueue belongs to
one current, authorized installation, user, service and generation with a
durably admitted session and completed mutual confirmation. No spent
opening can be admitted again for that generation. After retirement is
acknowledged, no later event, including recovery, commits more work for the
retired grant. Include resource ceilings, terminal failure and ordered
delivery in the state invariants. Separate safety from progress under
explicit scheduling, connectivity and storage assumptions.

1. Inventory every path from packet receipt to backend effects. Record the
   corresponding Rust entry point, proof, trusted inputs and negative test.
   The [current proofs](../../crates/connect/verification/README.md) cover
   individual executable decisions and abstract models. Start by joining
   the admission, durable reservation and dispatch transitions.
2. Use a deterministic Rust transition core shared by the runtime and
   verifier. Represent I/O as requested effects and explicit completions.
   Prove that late completions, cancellation, retries and recovery preserve
   the invariants. Require a refinement argument from each implementation
   transition to the model, including every error path.
3. Prove ownership transfer across the gateway, witness and backend. Cover
   competing owners, stale replies, partitions, uncertain commits, and
   queued work before claiming end-to-end coverage. Model the wire boundary
   and the actual async driver, including teardown.
4. Run all Connect proof harnesses in CI. Reject unreviewed assumptions,
   unchecked external bodies and proof-only implementations that diverge
   from shipped code. Maintain an explicit list of remaining trusted code.
   For every assumption, identify its owner and a test or external review.
   Require independent assessment of the composed theorem and its limits.

Initially trust the specified cryptographic operations, entropy, Verus and
its solver, Rust toolchain, runtime scheduling, OS isolation, durable storage
contract and independent freshness source. Full verification of those layers
is a separate research undertaking. Do not describe the deployed system as
fully verified while those assumptions remain. Protocol review and physical
recovery tests continue in parallel.

## What the gateway remembers

A **grant** is permission for one installation of one app to connect to one
service as one user. Alice's Selah installation on her phone and her Selah
installation on her laptop have different grants. Imago on the same phone
has a third grant. Revoke just the lost phone's grants. The service still
decides which objects Alice can read.

The grant ID is a public selector. A separate random secret establishes
possession. Rotation uses a fresh ID and secret and a higher generation.
The **policy revision** advances on administrative changes across the whole
registry. Changing the laptop must preserve the phone's replay history.

A **session ID** is a fresh random 32-byte label for a connection attempt.
An accepted opening spends the label even if the handshake subsequently
fails. The server refuses a repeated label for that grant generation after
a restart. Packets, playback position changes and songs on the same open
stream do not each spend another ID. A reconnect does. Apps that open one
connection per request can exhaust the allowance quickly.

At an illustrative cap of 16,384 openings, 10 per day lasts about 4.5 years,
100 per day about 164 days. The raw IDs take 512 KiB per full grant.
The database fixture repeats 40 bytes of scope in each 72-byte key, giving
1.125 MiB of keys before database overhead. Measure real reconnect rates,
warn well before capacity, refuse further admissions at capacity and rotate
in person. Never expire IDs from a current generation. The fixture retains
old generations. Reclamation needs its own recovery proof and tests.

## Evidence available before installing the second machine

- [Crate controls and audit](draft-1-crate-audit.md) cover cancellation,
  rotation, policy restore, capacity and deadlines.
- The [isolated peer](providers/src/handshake/network/owned/peers.rs) now
  sends the authenticated Draft 1 opening to the registry. The registry
  checks server, installation, service and generation. The
  [reference authority](providers/src/handshake/freshness/authority.rs)
  compares the current policy head, checks uniqueness and quota, and
  inserts the ID and increments its count in one immediate SurrealKV transaction.
  Only success can continue to key establishment. An uncertain write closes
  the registry. Administrative updates compare the old head and advance
  the revision by one. The ledger holds no installation secrets.
- Five database tests cover restart, duplicate races, abrupt process exit,
  lost acknowledgement, stale policy, revocation, rotation, quota and
  unrelated grants. The Rust provider suite passed 44 tests with three
  opt-in tests. Thirteen isolated revocation stages and eleven adaptive
  peer scenarios passed. These are separate processes on one computer.
  Each peer trial provisions a fresh synthetic grant. The restart tests
  explicitly reopen the same database.
- [Six Verus checks](../../crates/connect/verification/authority.rs)
  model one grant lineage, including loss of acknowledgement, crashes and
  recovery. Clearing the replay set on restore in a temporary negative
  control failed the history proof. See the [assumptions](../../crates/connect/verification/README.md#combined-authority).
- [Storage comparison](storage-probe/README.md) records the environmental
  limits of the measurements. SurrealKV 1.2.0 is the selected lab backend. redb remains a comparison.

The fixture uses a dedicated database worker and a local directory lock.
It does not implement remote access, production enrollment, credential
storage or an independent fault domain. The peer exercises the registry
admission and administrative paths. It has its own single-stream lifecycle
and does not run a deployed application's Registry::serve handler. The
older [file experiment](rollback.md) remains a comparison.

## 1. First boot and two-host baseline

Use the new ruix machine as gateway and a disposable echo backend. Use the
current development machine as the independent witness. Start with an
isolated test LAN and two synthetic clients. Record the channel revision,
kernel, filesystem, disk/cache settings, clocks, RTT and topology. Keep
credentials and host identifiers out of public evidence. Verify that
rolling back the gateway leaves the witness untouched.

Package the lab binaries and declare unprivileged service accounts, private
state directories, resource limits and out-of-store secrets. Keep the
witness database on local durable storage on its own host. Never share its
database file over the network. Start the administrative recovery path
before enabling the gateway. Run the [storage probe](storage-probe/README.md)
on each disk, first on disposable volumes, then under realistic load.

**Gate** — Both hosts boot independently. Gateway rollback leaves the
witness data unchanged. No public listener, real accounts or production data.

## 2. Remote authority and recovery

Move the authoritative policy head and exact consumed-ID set together to
the witness. Keep installation secrets and authenticated policy snapshots
on the gateway. One authenticated, tightly scoped witness operation per
new opening is acceptable for the first trial. A media stream should not
require a witness round trip per packet. Evaluate this cost with actual
short requests too. No offline admission or automatic blank initialization.

Implement a private, mutually authenticated administrative transport using
the project's reviewed hybrid facilities. Separate permission to consume
from permission to change policy. Bind requests to the server and a fenced
owner epoch. Reject stale owners, concurrent writers and stale policy.
Implement bounded queues and deadlines. Isolate storage I/O from the
packet loop. The current synchronous callback serializes work under the
registry lock and must not perform remote I/O on a Tokio worker.

Stage and sync a recoverable candidate policy before advancing its head.
Publish only the matching snapshot. On lost acknowledgements, stop and
reconcile against the independent authority. Never auto-advance the authority
from local disk. On witness disconnect, refuse new attempts and invalidate
active work on loss of confirmed authority. Define and test a bounded
freshness interval for existing sessions and a revocation acknowledgement
that includes gateway drain. Keep the earlier policy until recovery succeeds.

**Gate** — Test concurrent gateways, duplicate openings, policy updates,
one-sided restore, stale system generation, disk full, lost replies,
network partition, clock changes, process kill and power loss at each
publication boundary. Require zero reaccepted spent IDs, zero stale
dispatches and no new backend commits after acknowledged retirement.
On loss of the witness's own history, stay closed and reprovision affected
grants unless an independently current copy is available. Restoring both
sides from the same backup is outside the guarantee.

## 3. SurrealKV qualification and reproducible gates

Qualify direct SurrealKV first. If application queries justify embedded
SurrealDB later, implement a separate adapter and logical migration. Never
point SurrealDB at the raw witness directory. Test export and import of
the policy head, quota counters and exact spent set against independent
freshness evidence, then repeat the admission and recovery suite. Verify the exact native sync
configuration, pin and audit each resolved graph, and check musl builds on
CI. Record clean build cost, resident memory, disk growth at capacity,
p50/p95/p99 latency, cold restart time and recovery under writes. Reject
any backend that loses acknowledged state. Choose on operational cost and
maintainability after that gate.

Automate separate QEMU gateway, witness, rollback and recovery tests.
Add an executable shared policy check where it improves the connection
between Rust and Verus. Extend the model to owner fencing, administrative
transactions with uncertain outcome and concurrent grants. Verify the
remote implementation against the same test histories.

## 4. Independent reviews and client pilot

Start the dependency inventory and [protocol review](crypto-review.md)
in parallel. Freeze an exact source snapshot and record which revision
each reviewer evaluated. Track the following separately.

1. Dependency provenance, advisories, feature selection, build inputs,
   maintenance ownership and Linux/Android support. Compare a single
   provider build with the current RustCrypto/Dalek build. Keep independent
   reference implementations in tests and their vectors reproducible.
2. Independent specialist assessment of the complete Draft 1 specification
   and intended guarantees before freezing a wire version.
3. Implementation and deployment review of the actual provider, authorization,
   credential storage, erasure, recovery, gateway isolation and app integration.

Test Android on a spare physical device with synthetic credentials. Record
hardware-backed key availability, app update and reinstall, backup exclusion,
sleep/wake, Wi-Fi changes, cellular handoff, reconnect rates and battery use.
Use disposable Selah media first. Demonstrate that withdrawing a phone
grant leaves the laptop working and cannot authorize another service.

## 5. VPS rehearsal and release decision

Repeat the two-host tests with the witness on a VPS. Measure regional RTT,
outages, snapshot restoration and the effect on startup and reconnects.
The VPS sees timing and stable opaque identifiers. Keep secrets, usernames
and content off it. A sole VPS can itself be rolled back by its operator.
Decide whether to trust its recovery process, require a separate freshness
anchor, or reprovision after any uncertain restoration. Do not implement
automatic failover between independently writable witnesses.

**Release gate** — Record results, remaining risks, recovery instructions
and independent sign-off. Keep deployment deferred until a separate
post-1.0 decision.

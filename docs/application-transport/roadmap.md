# Ruix Connect roadmap after Draft 1

1 January 2027 · Research only. Use synthetic credentials and disposable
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
1.125 MiB of keys before database overhead. The fenced lab stores another
48 bytes per unused reservation for the owner and policy head, up to
768 KiB for that cap. Issuing the permit replaces this value with a
one-byte spent marker. Measure real reconnect rates,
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

The original single-host fixture uses a dedicated database worker and a local directory lock.
It does not implement remote access, production enrollment, credential
storage or an independent fault domain. The peer exercises the registry
admission and administrative paths. It has its own single-stream lifecycle
and does not run a deployed application's Registry::serve handler. The
older [file experiment](rollback.md) remains a comparison.

## Physical trials, 1 January 2027

The [two-host test](providers/two-host.sh) passed 24 cases in three
histories on the lab LAN. The [client](providers/src/handshake/freshness/authority/two_host/flights.rs)
and SurrealKV witness run on the development machine. The gateway and
disposable echo run on the physical machine. Each binds an ephemeral
UDP port to its private IPv4 address and connects to the other endpoint.
The script derives addresses from the pinned SSH connection and requires
a directly routed LAN without address translation. SSH carries setup,
test coordination and witness calls. All application data, the opening
pair and both confirmation flights cross UDP. There is no SSH fallback.

Client-first openings timed out on this LAN. After both sockets connect,
the gateway sends a one-byte test readiness signal. It grants no authority.
The client then sends the authenticated pair. Subsequent flights use
the peer datagram envelopes, fragmentation and replay window. The client
checks a fresh random 64-byte encrypted echo. The laptop exercises an
independent registry grant and a local handler on the gateway. Synthetic
keys and predictable session IDs are public. Use an isolated lab network.

The [stream trial](providers/src/handshake/freshness/authority/two_host/stream.rs)
transferred 64 encrypted records of 1,024 bytes each. The sender swapped
the first two frames, skipped five initial sends including an adjacent
pair and duplicated another frame. The receiver withheld three ACKs.
The existing ordered transport repaired the gaps using fresh authenticated
envelopes. The client checked all 65,536 plaintext bytes in order and
observed exactly 64 deliveries. Impairment was deterministic inside the
peers. The handshake and final completion marker still require delivery.
No interface or firewall settings changed.

Each gateway process gets its own SSH connection. The witness binds that
connection to an owner epoch and reopens the database between cases.
A local administrator advances the epoch by comparing and incrementing
the previous value in an immediate transaction. The gateway cannot
advance policy or claim an epoch over the test pipe. An older fixture
database without the epoch and v3 dispatch keys is rejected. Use a fresh disposable directory.

1. The phone echo succeeded and the laptop could use the same ID.
2. Losing a committed reservation reply stopped the echo and retired the registry.
3. A fresh process refused both spent IDs and accepted a new opening.
4. Withholding the head reply prevented restore.
5. Local cancellation suppressed a successful final witness reply.
6. Transferring ownership before the final reply blocked the old gateway.
7. Disconnecting the witness after confirmation blocked delivery.
8. A damaged request failed before the final policy check.
9. A previously numbered response to the final check could not start dispatch.
10. The old gateway received an approval delayed across ownership transfer.
   The witness refused its attempt to acquire the backend permit.
11. Cancellation while waiting for a permit caused release without an echo.
12. A supervised gateway worker exited with an issued permit. After
    reopening the witness, the administrator recovered the exact permit,
    advanced ownership and confirmed that its opening remained spent.
13. The original supervisor exited while its worker held the permit.
    The replacement refused to take over until the worker stopped. The
    witness then fenced the old owner and preserved the spent opening.
14. The phone streamed while a laptop handler held a second permit.
    Ownership transfer remained pending after the phone finished. It
    succeeded after the laptop handler finished and released its permit.
15. A transfer requested after permit issuance waited for the echo to finish.
16. A synced candidate preceded phone retirement. The gateway refused
    delivery and exited before publishing the new policy.
17. The next gateway matched the staged head to the witness, published it,
    refused the retired phone and preserved laptop history.
18. Replacing the gateway head with the former revision prevented restore.
19. Reconciling again preserved the laptop's second reservation.
20. A fresh authority admitted a new phone echo and laptop reservation.
21. The administrator requested phone retirement with an issued permit.
    The witness returned a pending result, then acknowledged the retry
    only after the gateway completed the echo and released the permit.
22. Recovery preserved the retirement and the laptop's independent history.
23. A third independent history established fresh phone and laptop state.
24. The gateway process exited after queuing work. The controller discarded
    the first application fence reply and retried. The old job could no
    longer commit. A clean registry on the development machine used the
    trusted fixture policy and witness alone, refused the old phone ID and
    admitted a new one. No gateway filesystem or lock was used for recovery.

The gateway used Linux 6.12.121 and ext4 with write-back caching. The
development container used Linux 7.0.14 and ZFS. Both clocks reported
1 January UTC. The earlier SSH control baseline was 1.0 ms median
over 20 samples. UDP application latency was not measured. The selected system manifest recorded channel
base `d2ab2bc` with local changes. The booted generation differed from
the selected generation. No generation was switched or rebooted.

From `docs/application-transport/providers`, run the local process test
with `cargo test --locked --release --features rust two_host::separate_processes`.
For the physical run, use an x86-64 Linux build host with the Rust musl
target, musl compiler, strip and Python 3. Supply a pinned noninteractive
SSH wrapper for a disposable lab target with root access, GNU-compatible
chroot, timeout and executable /tmp. Keep the checkout on persistent storage.

```sh
bash two-host.sh "$SSH_WRAPPER" "$EXPECTED_HOSTNAME"
```

The wrapper stages a checksummed test executable, runs it as UID and GID
65534 and removes the temporary files on exit. See the [proof scope](../../crates/connect/verification/README.md#single-request-delivery).
The control channel matches each numbered reply to the owner and request.
A line must end in a newline within 1,024 bytes. Unexpected, truncated and
stale replies fail closed. The lab syncs public heads and a recovery marker
containing a scoped session key, without storing credential secrets.
The admission callback
still blocks in a dedicated test process. Both asynchronous checks have
five-second response deadlines. Never run this callback on a packet loop.

### Backend fencing and revocation drain

The [worker](providers/src/handshake/freshness/authority/dispatch.rs)
allows up to eight active effects on different grants. Each must have a
distinct server, installation and generation tuple. A bounded eight-entry
queue feeds one transaction worker. An earlier one-entry queue sometimes
rejected a simultaneous request before the worker read the first.
Before issuing a permit the worker checks the exact spent key, issuing
owner and policy head in one immediate transaction. It consumes the
right to dispatch and records the holder. A stale preliminary approval
cannot authorize work.

An administrative request during execution records the intended change
and returns `WouldBlock`. Admissions stop. Every holder must release
before the administrator can retry the same operation. Competing changes
are refused, including after reopening the database. The short echo ends
when the send returns. The stream holds its permit through cumulative
transport acknowledgement. Neither establishes application persistence.

### Abandoned permit recovery

The [supervisor](providers/src/handshake/freshness/authority/two_host.rs)
waits for its exact child to exit with the designated test status and
reacquires the gateway directory lock. The driver requires a matching
owner receipt and successful supervisor exit on the pinned connection.
Only then can it clear that connection's exact held ticket. The replay
key remains spent. The test includes reopening the witness before
recovery. A timeout, unexpected exit or SSH disconnect leaves the fence
in place. The supervisor is trusted. Its child owns the entire backend
and starts no independent descendants.

If the supervisor exits first, the [replacement](providers/src/handshake/freshness/authority/two_host/replacement.rs)
uses a separate authenticated connection to the same host. It must acquire
the supervisor and gateway directory locks and present the worker's saved
ticket for that owner. The first probe found the worker still active.
The second held both locks while the witness checked the single remaining
holder and pending transfer, cleared the holder and advanced the epoch in
one immediate transaction. Reopening the witness rejected the former epoch,
a repeated recovery and reuse of the original session ID.

This test trusts a stable directory on one host and cooperative processes
that hold the lock throughout backend work. The worker creates its marker
before the simulated supervisor exit. A missing marker, replaced directory,
multiple remaining permits or unresolved policy update needs separate recovery
evidence. Do not clear a permit solely because SSH or a timer expired.

### External application and gateway loss

The [test application](providers/src/handshake/freshness/authority/backend.rs)
runs a separate process for each operation on the controller host. It
serializes commands with a directory lock. Its independent SurrealKV
database records the owner, queue, counter and receipts. The commit checks
the queue epoch against both the caller and current owner. It increments
the counter and marks the job complete in one immediate transaction.
A lost reply can be recovered from the stored receipt. A receipt for a
different application cannot release a permit.

The controller can transfer a pending claim if every remaining permit
belongs exclusively to the same application and that application has
durably advanced its epoch. A mixed local permit still blocks transfer.
Unfinished old work stays spent and can be discarded. This provides
at-most-once effects and can lose work. The controller, exclusive routing
of effects, application identity and its durable state are trusted. The
test models an unavailable gateway by exiting its process. It leaves the
host running. It does not establish tolerance of a shared storage rollback,
independent network partitions or a compromised controller.

The eight-holder regression uses synthetic grant keys, refuses a ninth
permit and drains in arbitrary order after restart. The network stream
still exercises two real fixture grants. See the
[driver proof](../../crates/connect/verification/README.md#asynchronous-dispatch-and-drain).
Production credentials, authenticated application receipts, protocol
review and wider proof coverage remain open.

Follow the [power test runbook](power-readiness.md) for the recovery results
and physical procedure. The clean rehearsal and all four manual
power cuts passed on the physical SSD. The two-host suite passed again
after recovery. Physical interruption during active writes and independent
application storage failure remain open.

### Abrupt guest shutdown

Run the [VM test](providers/power-cut.py) from the same directory with
a trusted x86-64 Ruix kernel, dynamically linked musl BusyBox and matching
musl loader. It requires QEMU, cpio, /sbin/mkfs.ext4 and the same musl
build tools. The runner creates its own disk and initramfs under target.

```sh
python3 power-cut.py "$KERNEL" "$BUSYBOX" "$MUSL_LIBC"
```

The five-boot test passed with the v3 dispatch record. Four abrupt VM
stops covered ownership, retirement, reservation and a held permit with
a pending takeover. The recovering guest checked that admissions remained
blocked until the old holder was accounted for, refused spent IDs and
enforced the original quota. The separate continuous-write test compares
the recovered database with acknowledgements observed outside the guest.
The host kernel and disk remained powered throughout.

## First end-to-end application test

The [Selah v0.1.0 pilot](selah.md) passed on the two private hosts.
Both installations fetched the same verified object over encrypted UDP.
The test covered a wrong service, replay, active revocation, separate
restarts, saved progress and loss of the witness. The witness calls use a
pinned SSH stream and the processes live for the trial. The remaining
work below targets independently supervised services and application
write recovery.

1. Start the gateway and a disposable application as separate unprivileged
   processes. Run the witness independently on the other host. Replace
   the SSH test pipe with authenticated, bounded witness calls. Keep
   policy changes separate from admission and persist each role's state.
2. Provision two independent client installations. Both must use the wire
   protocol. Fetch a known object from a disposable Selah library and
   compare its digest at each client. Exercise an application write with
   a durable request ID and count its committed effects independently.
3. Interrupt the reply after commit. Retry, restart and restore stale
   gateway state. Reject replay of the original opening. A fresh opening
   retrying the same application request must leave exactly one effect.
   A session ID alone cannot deduplicate retries across new sessions.
4. Revoke one grant during an active stream and queued write. After
   acknowledgement require zero further retired commits, including after
   restart. Verify the other client can still read and neither client can
   reach an ungranted service. Partition the witness and verify refusal
   of new work and the agreed cutoff for existing sessions.

Record the session, grant generation, owner epoch, application request ID
and durable outcome at each boundary using synthetic identifiers. Compare
event order using explicit acknowledgements across hosts. Keep keys and
payloads out of the evidence. Repeat the matrix after separate gateway,
witness and backend failures.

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
before enabling the gateway. Repeat the [storage probe](storage-probe/README.md)
on each disk under realistic load. The first disposable runs recovered all 256 records per engine on both hosts.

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

# Counter freshness and in-person recovery

A MAC authenticates a saved counter value. Checking it against an
independently current floor establishes freshness. The [counter fixture](providers/src/handshake/counter.rs)
compares two files in the same temporary filesystem. Restoring both to
the same older state will pass that check. Keep this a release blocker.

## Android

Run `ANDROID_HOME=/path/to/sdk bash emulator.sh counter` in providers.
The existing disposable API 35 x86-64 emulator runner builds and installs a
[permission-free instrumentation APK](providers/android/Probe.java). This
framework-only lab uses JDK 17, android-36 and build-tools 36.0.0. The temporary
APK signer is unrelated to the protocol or app distribution. No production
credentials, connected phone or public enrollment are involved.

The probe generated a non-exportable HMAC-SHA-256 key in Android Keystore,
wrote a tag for floor 1, replaced it with a tag for 2, then restored the
original tag. Reopening the key and recomputing the tag for 1 matched.
Deleting the key and generating another under the same alias made that
comparison fail. This is an application file restore within one process.
The AVD reported [software level 0](https://developer.android.com/reference/android/security/keystore/KeyProperties#SECURITY_LEVEL_SOFTWARE)
and no StrongBox. It says nothing about physical rollback-resistant storage.

* Keep the installation credential protected with an app-specific
  [Keystore key](https://developer.android.com/privacy-and-security/keystore).
  Inspect the actual security level on each phone. The draft uses the
  installation secret as HKDF input. Wrapping it with a device key still
  exposes plaintext to the app during derivation. The HMAC probe tests
  storage semantics only.
* Exclude credential and counter state from migration and backup. Use
  [noBackupFilesDir](https://developer.android.com/identity/data/autobackup)
  for local state. Backup exclusion cannot establish a monotonic counter.
  [KeyMint rollback resistance](https://source.android.com/docs/security/features/keystore/implementer-ref#rollback-resistance)
  concerns permanent deletion of a protected key. StrongBox availability
  alone does not establish that an app has a general monotonic counter.
* Keep the strict client reservation rule. A server floor can reject a
  previously accepted opening. It cannot detect reuse of a reservation
  that never reached it. Without a trusted local freshness source the
  current profile remains experimental. Do not silently reset to zero,
  probe the public endpoint for a floor or automatically advance on silence.
  Test app update, cleared storage, uninstall, transfer, OS restore and
  key invalidation on actual target phones before approving any profile.

## Ruix server

Keep mutable state separate from system generations and service rollback.
Bind the authoritative record to server, grant, role, generation, status
and floor. Protect revocations as well as counters. A stale grant registry
can revive a revoked credential even with a correct per-grant floor.

A [TPM 2.0 NV counter](https://tpm2-tools.readthedocs.io/en/latest/man/tpm2_nvincrement.1/)
is a candidate independent anchor. No TPM device was exposed on this host.
Evaluate a provisioned index with a pinned identity and restricted update
and deletion policy. A globally incremented number alone cannot distinguish
two different registry snapshots at one revision. Require a unique,
authenticated binding of each revision to the entire registry, or a
separate trusted registry service that atomically stores that binding.
Test lost power at each persistence boundary, concurrent writers, TPM
clear, replacement, rate limits and write endurance before adoption.
Until then the witness in the lab models an assumption.

## Recovery rule

On missing, inconsistent or uncertain state, stop the affected grant and
discard live sessions. With trustworthy server state, revoke the old
installation first, persist the revocation, then provision a fresh grant ID,
secret and generation in person. Start new counters only for that identity.
If the server authority itself is lost, keep admission closed, rebuild from
an independently trusted inventory or retire the affected server identity
and re-enroll all affected devices. Never accept a restored snapshot as
current merely because it has a valid tag.

## Can Android omit the session counter?

**Keep draft 0 unchanged. Prototype a separate server-led profile before
requiring hardware counters on family phones.** The ordered floor gives
constant server storage per grant. Resetting it on the client alone would
cause silent refusals. Replacing it with a challenge alone would allow a
recorded opening to trigger fresh replies. That changes the silence contract.

The [decision experiment](providers/src/handshake/freshness.rs) models an
alternative. Each attempt uses a new 32-byte random identifier from the
device OS. A generation-scoped server ledger remembers every accepted ID.
It must authenticate the opening and check the active grant before access,
serialize concurrent admissions and atomically commit a unique insertion
before allocating the carrier or replying. The preselected installation
secret, service and generation still determine authority. A fresh identifier
alone grants nothing. A duplicate gets no response. Do not allow early data.

This borrows the single-use recording idea in
[RFC 8446 §8](https://www.rfc-editor.org/rfc/rfc8446#section-8), with no
ticket issuance, public enrollment or time-based eviction. The model tests
client restart, duplicate draws, replay after restart, unauthorized writes,
capacity exhaustion and uncertain commit. A stale ledger accepts an old
opening in the negative control. The tests use a set and synthetic snapshots.
They do not implement durable transactions or change the cryptography.

A limit of 16,384 sessions per grant would cost 512 KiB in raw identifiers
plus indexing and persistence. At ten starts per day this is about 4.5
years. A reconnect loop could consume the allowance much faster. Reject
new sessions at capacity, warn the administrator well before exhaustion,
and rotate in person before retiring the old generation's ledger. Never
evict a live entry to make room. A copied valid opening that was never
received can still arrive first. Handle that race and reply limits as in
the current profile. Lost local credentials still require reprovisioning.

A new profile needs a distinct version, full identifier binding throughout
the authenticated context, envelope and key schedule, revised packet sizes
and vectors, a transactional authority outside system rollback, revocation
tests and independent review. The existing 64-bit field cannot simply be
reinterpreted. For now the integrated test retains both durable floors.

## Persistent ledger experiment

In providers run `cargo test --locked --release --features rust handshake::freshness`
on Linux. The [file prototype](providers/src/handshake/freshness/persistent.rs)
owns a private directory lock and one synthetic grant. It stores a format
marker, 16-byte grant ID, generation, active flag and sorted unique 32-byte
identifiers. The tests deliberately cap the set at two entries. Admission
uses a synthetic authentication verdict and checks the binding, active
status, capacity and uniqueness before writing. An offline transition must
persist revocation before rotating to a different ID and higher generation.
The credential itself remains outside the ledger.

An update writes a SHA-256 snapshot digest to the witness first, then the
local snapshot. Each replacement uses exclusive temporary creation, file
sync, rename and directory sync. Success is reported only after both writes.
An uncertain write disables that owner. Reopening compares the complete
snapshot with the witness and validates the encoding. Tests cover competing
ownership, replay after restart, exhaustion, revocation across restart,
rotation, stale local snapshots and a forced failure between replacements.

The witness is a second directory under the same temporary root. Its digest
is neither an authentication mechanism nor an independent freshness source.
Coordinated rollback remains possible. This lab also rewrites the whole
snapshot on each insertion. It does not implement a production database,
actual credential issuance, live session cancellation or a new wire profile.
Draft 0 retains its existing counter requirements.

[Draft 1](../../crates/connect/FIXED-DRAFT-1.md) now feeds a complete
authenticated opening through this Linux ledger in a restart test. The
same simulated witness limitations apply.

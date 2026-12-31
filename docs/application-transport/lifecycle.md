# Local prototype — from installation grant to backend stream

**Decision:** keep grant handling independent of the eventual network
transport. The local prototype enforces per-installation access and closes
affected streams on a policy change. It does not establish public silence.
A previously valid opening still caused a reply while the grant was active.

## What ran

The [Rust example](lab/examples/lifecycle.rs) runs both ends in one process.
It uses the same Clatter 2.3.0 PQINpsk1 fixture as the [admission study](admission.md),
ML-KEM-768 and a unique synthetic PSK per installation. This fixture also
has a client static KEM key, unlike the certificate-free DTLS control in
the [recovery study](recovery.md). Its use here is not a selection of a
production protocol. There is no outer packet format, network listener,
public credential API or production secret.

The supplied installation ID selects one grant in a sorted map. Neither
the source IP nor a client-provided username establishes identity. The
requested service must match the grant. The responder checks the first
message and enrolled device public key before invoking a reply callback.
The client then uses the library's transport state to send an empty
authenticated record. Only successful receipt on this fresh session
opens a Unix socket pair representing a private backend. The server
supplies the user and service from its registry. Test data is decrypted
before delivery to the socket. No actual Selah or Imago process runs.

The harness owns the gateway side of each socket. A policy refresh drops
the stream and its channel if the original grant disappeared or changed.
The backend observes EOF. Data already delivered cannot be recalled.
Stream handles are process-local, never network credentials.

## Observations

| Scenario | Result on Linux and Android emulator |
|---|---|
| Missing policy, unknown installation, wrong service or PSK, different device key with correct PSK, short or oversized opening | No reply callback |
| Client stops before confirmation | No backend |
| Lost reply and identical retry while pending | Same reply, same handle and original deadline. Only one confirmation succeeded |
| Expired handle, then same opening and old confirmation | Old handle rejected. New reply, no backend from old confirmation |
| Revocation during a pending exchange | Reinstating the grant did not revive pending confirmation |
| Revocation between two records | Earlier queued bytes delivered, later record refused |
| Unread backend | Full nonblocking socket closed its stream. Other stream remained usable |
| Alice's Selah phone revoked with two streams open | Both sockets reached EOF. Further delivery and reconnect refused |
| Same user's Selah laptop and Bob's Imago | Existing streams continued to deliver data |
| Replace laptop PSK | Old stream closed, old credential refused, replacement connected. Imago unaffected |
| Lose trusted policy | Remaining sessions removed, Imago socket reached EOF |
| New gateway with stale snapshot or altered snapshot carrying current revision | Refused both. Current snapshot admitted Bob and still refused the revoked phone |

## Scope of the evidence

- Offline provisioning is simulated with test constants and newly generated
  device keys. The trusted reference is a separate in-memory policy supplied
  by the test. Equality checks the entire snapshot. A real freshness
  authority, secure storage, recovery after disk loss and grant issuance
  are outside this experiment. Restoring both copies together is unsafe.
- The fixed input lengths apply only to the pinned empty-payload fixture.
  The callback receives complete messages. It cannot demonstrate router
  silence, bounded reassembly, path MTU behavior or protection from overload.
  The absence of an IP-based grant is intentional. A shared-NAT network
  trial is still outstanding.
- The split begin/confirm interface lets a policy refresh run while a
  client is away. Controlled thread barriers exercise two specific
  interleavings. The convenience connect method remains synchronous.
  A caller must use the split interface for network waits. Pending entries
  are removed on policy change, consumed by confirmation or expired lazily.
  A blocked or short backend write closes that stream. A prefix already
  accepted by the socket may be readable. This is a lab overload policy,
  not suitable flow control for a real media application.
- A repeated valid opening is distinguishable from traffic sent without
  credentials. Do not interpret the no-reply checks as evidence of freshness.
  The next decision needs a reviewed transport's replay and retransmission
  rules, including how to treat an honest retry after a lost response.
  Keep the endpoint private pending that decision and independent review.

## Repeat

From `docs/application-transport/lab` with no external services:

```sh
cargo test --locked --example lifecycle
cargo run --release --locked --example lifecycle
cargo clippy --locked --example lifecycle -- -D warnings
```

For Android use the [NDK linker setup](measurements.md) for each target.
With a dedicated emulator selected and the default Cargo target directory:

```sh
cargo build --locked --example lifecycle --target aarch64-linux-android
cargo build --locked --example lifecycle --target x86_64-linux-android
adb -s "${ANDROID_SERIAL:?}" push target/x86_64-linux-android/debug/examples/lifecycle /data/local/tmp/
adb -s "$ANDROID_SERIAL" shell /data/local/tmp/lifecycle
```

Tested on x86_64 Linux and as an x86_64 native executable in an Android
API 35 emulator. ARM64 linked with NDK 26.3.11579264 API 26. No physical
phone, APK, hardware Keystore, mobile handoff or battery test was involved.

## Concurrency run

Five tests passed on Linux and the Android API 35 x86_64 emulator. For
the full suite use `cargo test --locked --example lifecycle`. For the
emulator build the test executable with `cargo test --locked --example
lifecycle --no-run --target x86_64-linux-android` and push the executable
printed by Cargo instead of the ordinary example. The ARM64 test binary
linked but was not run. See the [retry and transport study](transport.md)
for the experiment's limits and independent network controls.

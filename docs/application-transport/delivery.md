# Reliable delivery behind admission

## Decision

Keep KCP as a **research carrier** for a direct TLS and Noise comparison.
It let us authenticate each emitted datagram before creating a responder
or feeding any bytes to the reliable transport. It handled retransmission
and ordering without a TUN device, IP stack or reliability implementation
in ruix. This still leaves a security-sensitive outer layer. No candidate
tested here provides the whole ruix-connect profile out of the box.

The [isolated fixture](delivery/src/main.rs) is separate from ruix-connect.
It uses disposable constants, no sockets and one installation, service and
conversation. It deliberately omits persistent counters, session lifecycle,
an asynchronous driver and hardening against malformed authenticated input.
Do not use it for deployment or copy its key handling into applications.

## What ran

The fixture uses [KCP 0.6.0](https://docs.rs/kcp/0.6.0/kcp/struct.Kcp.html)
in message mode, its default congestion window behavior and 10 ms simulated
ticks. The application supplies I/O and time. Each output, including ACKs
and retransmissions, gets a fresh directional counter and an HMAC-SHA-256
tag under a separate directional test key. A 1,200-byte limit leaves 1,144
bytes after the 16-byte selector, 8-byte counter and 32-byte tag. A KCP
segment has a 24-byte header, leaving up to 1,120 data bytes. Every output
was checked against the cap.

The receiver checks the active flag, length, selector, MAC and increasing
counter before creating KCP state or calling KCP input. An altered segment,
wrong directional key, invalid lengths and disabled grant left the receiver
without an engine or queued output. This checks call ordering in a simulator.
It does not measure kernel allocation, IP fragment handling or network silence.
The [earlier UDP capture](udp.md) used a different, first-record-only gate.

The inner control uses Clatter 2.3.0's existing
[hybridNNpsk0 pattern](https://docs.rs/crate/clatter/2.3.0/source/src/handshakepattern.rs)
with ephemeral X25519 and ML-KEM-768, ChaChaPoly and SHA-512. Neither
endpoint has a static asymmetric key. A wrong inner PSK failed on the first
handshake read. That check needs the entire first message. Only the outer
MAC protects the preceding transport work and ACKs. The responder should
require a protected client confirmation before dispatching an application.

The first message measured **1,232 bytes** and the reply **2,320 bytes**.
The [hybrid implementation](https://docs.rs/crate/clatter/2.3.0/source/src/handshakestate/hybrid.rs)
sends both public keys for an ephemeral token. In this pattern the response
also contains a KEM ciphertext. Both messages exceed the available payload,
requiring at least two and three KCP data segments. Their 3,552 bytes combined
exceed the previous TLS control's 2,904 bytes (1,527 + 1,313 + 64, excluding
outer framing). Different patterns and confirmation semantics limit this
comparison. A smaller first message alone does not imply a smaller exchange.
The [upstream caveats](admission.md) still apply. No independent audit or
formal proof of this hybrid composition was established.

## Results

Each trial completed the real hybrid handshake and delivered and decrypted
32 KiB in each direction. Counts are emitted datagrams including ACKs and
dropped packets, through delivery of the final message. They exclude injected
copies and any later ACK drain. These are deterministic simulations without
link delay or bandwidth constraints, so they say nothing about real throughput.

| Single change per trial | Through second handshake read | Total client / server |
|---|---:|---:|
| Clean delivery | 8 | 41 / 43 |
| Drop first client packet | 9 | 42 / 43 |
| Drop first server ACK | 10 | 42 / 44 |
| Drop first server handshake data packet | 9 | 41 / 44 |
| Drop one full data packet | 8 | 42 / 45 |
| Swap two full packets in one batch | 8 | 42 / 45 |
| Duplicate every emission | 8 | 41 / 43 |

A retransmission is reauthenticated with a new counter. Exact copies are
discarded. Reordering turned one valid packet into a loss under the strict
counter rule. KCP recovered, at extra cost. A bounded replay window is worth
testing on turbulent paths. Nothing here verifies the new gate with Verus.

**Restart remains a blocker.** With the same test key, an old packet was
excluded by a live receiver, accepted into KCP by a fresh receiver and
excluded when the last counter was restored. This showed renewed access
to the parser, with no demonstration of an authenticated application session.
A production design also needs to protect against stale snapshots, counter
reuse, delayed packets across conversations, revocation during retries,
address spoofing and exhaustion by an enrolled peer. MACs leave metadata
visible. The receiver cannot prevent an attacker from sending IP fragments
just because legitimate packets are small.

## Alternatives screened

- [sctp-proto 0.11.0](https://docs.rs/sctp-proto/0.11.0/sctp_proto/)
  also accepts caller-supplied datagrams. Gate before
  [Endpoint::handle](https://docs.rs/crate/sctp-proto/0.11.0/source/src/endpoint/mod.rs)
  to avoid public parsing and association creation. Its reliable ordered
  reordering and retransmission tests passed locally. It provides multiple
  streams and association management. The extra setup and control traffic
  need measurements with the same outer budget. No integrated SCTP or
  Android result is claimed.
- [Quinn's protocol endpoint](https://docs.rs/quinn-proto/0.11.19/quinn_proto/struct.Endpoint.html)
  also permits filtering before input. A simple 56-byte wrapper around a
  [1,200-byte QUIC Initial](https://www.rfc-editor.org/rfc/rfc9000#section-14.1)
  needs at least 1,256 UDP payload bytes. This exceeds the lab budget and
  the 1,232 bytes available at the IPv6 minimum MTU without extensions.
  The [existing Quinn configuration](../../crates/connect/README.md)
  also lacks a demonstrated external enrollment PSK path.
- The KCP crate has a small direct dependency list (bytes, log, thiserror).
  It still requires a driver, bounded queues, session routing and congestion
  testing. The default ordered conversation can delay later media behind a
  missing packet. Keep SCTP available if independent streams matter.

## Repeat

From the repository root, use the independent Cargo workspace.

```sh
cd docs/application-transport/delivery
cargo run --locked
cargo clippy --locked -- -D warnings
cargo fmt -- --check
```

Linux x86-64 and an Android API 35 x86-64 emulator produced identical counts.
ARM64 linked only. For a disposable emulator and NDK 26.3.11579264 use

```sh
tools="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$tools/aarch64-linux-android26-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$tools/x86_64-linux-android26-clang"
cargo build --locked --target aarch64-linux-android --target x86_64-linux-android
adb -s "${ANDROID_SERIAL:?}" push target/x86_64-linux-android/debug/delivery-control /data/local/tmp/
adb -s "$ANDROID_SERIAL" shell /data/local/tmp/delivery-control
```

For the independent SCTP checks, run in an unpacked sctp-proto 0.11.0
crate with its published lockfile.

```sh
cargo test --locked --lib -- test_assoc_reliable_ordered_reordered test_assoc_reliable_retransmission
```

Next compare the existing TLS adapter and the hybrid Noise control on the
same carrier, including actual packet capture under loss. Measure application
confirmation time, memory under load, Android binary cost and revocation.
Resolve replay state across restarts before considering a public endpoint.

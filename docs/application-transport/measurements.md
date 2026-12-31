# Reproducing the first experiments

2026-12-30, x86_64 Linux. Run from this directory. The lab uses its own
Cargo workspace and lockfile. It adds no production dependency. Only
disposable test values are used. Never put real keys on a command line.

## Clatter

The [second experiment](admission.md) extends this harness with PQINpsk1,
bidirectional transfers and release timings. The table below records the
original run.

```sh
cd lab
cargo run --locked
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang"
cargo build --locked --target aarch64-linux-android
```

[Source](lab/src/main.rs), [manifest](lab/Cargo.toml) and [lock](lab/Cargo.lock).
Clatter 2.3.0, RustCrypto ML-KEM 0.2.3, ML-KEM-768 for both static
and ephemeral keys, ChaChaPoly and SHA-512. No PQClean. Empty handshake
payloads. Both positive cases completed and delivered four test bytes.

| Pattern | First message | Reply | First read |
|---|---:|---:|---|
| PQIK | 3,488 B | 2,208 B | Accepted without an enrollment list |
| PQIKpsk1, matching | 3,488 B | 2,208 B | Accepted |
| PQIKpsk1, mismatched | 3,488 B | No write attempted | Rejected |

These are library bytes before framing. At 1,200 usable bytes per datagram
they require at least three and two chunks respectively. That is arithmetic,
not a packet capture. A transport must account for headers and path MTU.
The in-memory test establishes neither packet silence nor replay behavior.

The executable linked for Android arm64 with NDK 26.3.11579264, API 26.
The x86_64 build also ran as a native executable on a disposable API 35
Android emulator. Both sizes, the four-byte transfer and the mismatch
result matched Linux. To repeat on a dedicated emulator, set ANDROID_SERIAL
to its adb serial and run from the lab directory with Cargo's default target
directory.

```sh
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android26-clang"
cargo build --locked --target x86_64-linux-android
adb -s "${ANDROID_SERIAL:?}" push target/x86_64-linux-android/debug/transport-measurement /data/local/tmp/
adb -s "$ANDROID_SERIAL" shell /data/local/tmp/transport-measurement
```

No physical phone was connected. No APK, ARM execution, hardware keystore,
battery or performance result is implied.

## OpenSSL

The [follow-up](symmetric-lab.md) adds a PSK-only control to this script.

```sh
python3 lab/dtls.py
```

[Loopback test](lab/dtls.py) requires [OpenSSL tools](https://docs.openssl.org/master/man1/openssl-s_client/)
with DTLS 1.3 and the named groups. Tested OpenSSL 4.1.1. Fresh
certificate-free server and client processes per case, TLS_AES_128_GCM_SHA256,
one allowed group, 32-byte synthetic external PSK or no client PSK.
The trace confirmed the selected PSK and named group in the final
ServerHello. OpenSSL labels the external PSK connection “Reused” even
though no saved session was supplied. This is a CLI interoperability
control, not an enrollment service or an identity database.

| Group | Matching client | Client without PSK |
|---|---|---|
| MLKEM768 | Connected, 7 received records | Failed, 1 received record |
| X25519MLKEM768 | Connected, 7 received records | Failed, 1 received record |

Counts are client trace records and may vary. They are not UDP packet
counts. One received record already disproves silence for this configuration.
The test asserts a response and failure for the negative control. A change
in behavior warrants inspection, not an automatic security pass.

## Conditional benchmark protocol

After admission review, use two isolated Linux endpoints and capture at
the outer interface and backend. Record source revisions, configuration,
hardware, MTU, raw runs, failure counts and capture hashes. Include shared
NAT, overload, cold boot, policy loss, revoked identities and reconnects.
Check application bytes delivered, peak pending memory, CPU time and
outbound packets separately. Stop for any unsolicited response or backend
access without authorization.

For passing configurations use identical synthetic fixtures and the same
phone and laptop. Compare warm and cold runs on LAN and a shaped 80 ms RTT
path with 0% and 1% loss. Repeat each short operation at least 30 times,
report median and p95, and publish the raw timings. Measure a 1 KiB round
trip, 100 thumbnails during a 100 MiB upload, sustained 25 Mbit/s playback
with seeks and cancellation, and recovery after Wi-Fi to cellular handoff.
Check byte integrity and isolation first. Record stalls, goodput, CPU,
peak memory, idle and playback energy, and binary sizes. Include TCP/TLS
and QUIC controls on private interfaces. These are proposed workloads,
not measurements. No configuration passed the public admission gate.

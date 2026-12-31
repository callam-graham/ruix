# Session replay and the cost of two handshakes over KCP

## Recommendation

Keep both implementations in the lab. The fixed Noise profile merits further
evaluation for native clients. The tests give no reason to write a new
cryptographic implementation. The largest measured latency cost came from
recovering a single lost handshake packet. First investigate the KCP driver
with pipelined traffic, queue limits, realistic delays and real mobile paths.
No production transport has been selected.

## Replay behavior

[The new receiver](delivery/src/lib.rs) uses a single installation, one
service, one active conversation and a single owner per state directory.
It stores a credential generation, highest session number and active flag.
The client reserves the next session on disk before sending. A fresh server
checks the directional MAC and generation, then commits the new session
before the KCP input call. Both sides write a temporary record, sync it,
rename it and sync the directory. Any I/O failure ends the experiment.
No per-packet disk write is required.

A process restart retires the whole previous session, including packets it
had never received. The client must reconnect with a higher session number.
During a live session a 64-slot window stores the latest sequence number
in each residue class modulo 64. A packet up to 63 behind the maximum can
be accepted once. Older packets and repeats fail. A retransmission gets a
fresh authenticated packet number. This is inspired by the sliding window in
[RFC 4303](https://www.rfc-editor.org/rfc/rfc4303#section-3.4.3).
The 64-byte envelope has four eight-byte fields and a 32-byte MAC. It differs
from the [previous strict-counter fixture](delivery.md), which remains
available as the negative control.

[Restart tests](delivery/tests/restart.rs) terminated a subprocess after
its first admission and reopened the record in the parent. Old sessions
stayed closed and a new session worked. Tests also cover failed writes,
damaged or missing records, a history oracle for out-of-order delivery,
counter boundaries, revocation in memory and after reload, and rotation.
Rotation requires prior revocation and advances the generation. The caller
supplies fresh test keys. The fixture does not manage a real keystore.

[Verus](delivery/verification/replay.rs) verified five obligations including
the two [shared executable predicates](delivery/src/decision.rs). The
abstract proof shows that a committed session cannot reopen across any
finite sequence of modeled commits, restarts, revocations and rotations.
It assumes the latest committed state survives. It does not prove the
filesystem, caller serialization, slot indexing, MAC, transport or key
custody. The separate grant and first-record proofs still pass.

**Limits.** The checksum detects accidental corruption. It cannot detect
restoration of a valid older file. Keep state outside rollback generations.
After a suspected rollback, disable the grant and provision new keys from
trusted current policy. Automatic rollback resistance would require an
independent trusted state source. The process test does not simulate power
loss. There is no concurrent writer protection, automatic timeout for an
abandoned session, or demonstrated cancellation of queued KCP packets.
An authenticated packet withheld before its first delivery can still arrive
first. The benchmark uses synthetic keys and fatal assertions for unexpected
input. It cannot be used as a public receiver.

## Matched Linux measurements

The [runner](delivery/compare.py) builds two stripped Rust executables.
Each fresh process runs both endpoints on one thread using connected IPv4
UDP sockets in a disposable network namespace. Linux netem delays each
direction by 1 ms. Loopback MTU is 1,280 bytes. Both use KCP 0.6.0 message
mode, the same 10 ms update interval, a 1,200-byte UDP payload cap and
identical outer authentication. AF_PACKET independently checked all UDP
counts, byte totals, sizes and absence of IP fragmentation. For loss trials
the client discards the first server handshake data packet after receiving
it. This is a controlled loss, not a random Internet loss model.

[OpenSSL 4.1.1](delivery/src/tls.rs) uses TLS 1.3 external PSK, only
X25519MLKEM768 and ChaCha20-Poly1305 with SHA-256. The synchronous
measurement adapter mirrors the private profile. [Noise](delivery/src/noise.rs)
uses the same hybridNNpsk0 configuration as the earlier delivery study.
Both must deliver a protected client confirmation to the server before
the timer stops. Timing includes client reservation, socket setup, server
commit and session setup. Then the server sends 64 sequential 16 KiB
messages. The client checks every decrypted byte.

Five alternating runs per condition, medians from [raw observations](delivery/results.txt).
Peak RSS covers the entire two-endpoint process. Packet counts include ACKs
through delivery, without waiting for a final drain.

| Profile | First reply loss | Confirmation ms | MiB/s | UDP packets | UDP bytes | Peak KiB |
|---|---|---:|---:|---:|---:|---:|
| TLS | No | 78.30 | 0.671 | 1104 | 1169853 | 9528 |
| Noise | No | 66.38 | 0.680 | 1105 | 1170031 | 2956 |
| TLS | Yes | 308.48 | 0.671 | 1105 | 1171077 | 9500 |
| Noise | Yes | 296.33 | 0.694 | 1103 | 1171079 | 2920 |

The Noise executable was 663,600 bytes and TLS was 525,560 bytes.
TLS dynamically loads libssl and libcrypto. Noise links the Rust crypto
code into the executable. The sizes cannot predict APK cost. The serial
message loop and KCP ticks limit throughput. The small differences do not
establish a streaming winner. No Android TLS or WAN measurements were made.

## Implementation assessment

The pinned [Clatter source](https://github.com/jmlepisto/clatter/tree/e73cb3a060546a924779c98469bfda07d23377f6)
implements a generic hybrid state machine with PSK processing, ephemeral
key generation, transcript handling, transport counters and rekey APIs.
The [upstream documentation](https://github.com/jmlepisto/clatter/blob/e73cb3a060546a924779c98469bfda07d23377f6/README.md)
reports no formal audit and omits SEEC. Its hybrid token rules are specific
to this implementation. The [Noise framework](https://noiseprotocol.org/noise.html)
alone does not establish the security of this hybrid profile.

- A narrow Rust adapter can expose one pattern, no negotiation, no early
  data, an explicit client confirmation and bounded records. This keeps
  established implementation behavior while reducing policy choices.
  A wrapper alone gives no assurance about the underlying implementation.
- A standalone fixed implementation could remove generic pattern handling
  but would make ruix responsible for transcript encoding, hybrid composition,
  confirmation, nonce lifecycle, rekey behavior, erasure and interoperability.
  It would leave the KCP driver and admission machinery unchanged. The
  measurements do not justify that maintenance cost.
- Before choosing either, require a stable specification and independent
  review of the exact hybrid pattern, key separation, session and service
  binding, replay storage and application dispatch. Require independent
  interoperability vectors, lifecycle and cancellation tests and Android
  key custody checks. The current synthetic profile does not bind deployment
  identities through a real enrollment store. This assessment is an internal
  evaluation only. Clatter remains outside ruix-connect.

## Repeat

From the repository root on Linux with hybrid OpenSSL, Rust, Verus,
Python 3, strip, unshare, ip and tc with netem support, run

```sh
cd docs/application-transport/delivery
cargo test --locked
verus verification/replay.rs
python3 compare.py
```

The capture requires unprivileged user and network namespaces. The runner
creates a fresh namespace and modifies only its loopback interface.

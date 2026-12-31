# Ruix ordered stream experiment

The [simulation](providers/src/handshake/ordered.rs) models one direction
of a private reliable stream. It has no sockets or wire encoding. It uses
chunk numbers as payload identities. It cannot yet carry application data.
The goal is to test whether a small state machine can support a future
alternative to embedded TCP without changing the cryptographic primitives.

## Simulation contract

* A sealed record would be split into immutable chunks. Retransmission
  keeps the chunk identity and bytes and requires a fresh authenticated
  outer packet number. The grant, service, session and direction must match.
  ACK and data authenticity is a caller precondition. An ACK indicates
  transport receipt only. Application release still requires record checks.
* Number chunks from zero and retire the session before wrap. Sender base
  is the first unacknowledged number. Next is the first unsent number.
  Keep at most eight outstanding. An authenticated cumulative ACK advances
  base only within the sent range. Reject future ACKs and ignore stale ACKs.
* Receiver base is the first missing chunk. Accept only the eight positions
  starting there, at most once per slot. Index by number modulo eight.
  Drain consecutive slots in order. Return the current cumulative ACK for
  duplicates so a lost ACK can be recovered.
* The simulator issues at most one new chunk per millisecond. Its initial
  window is four, grows by one per advancing ACK up to eight and halves
  on timeout with minimum one. Time the oldest outstanding chunk, restarting
  on ACK progress. Wait 200, 400, 800, 1,600 and 3,200 ms. Retry the oldest
  chunk on the first four expirations, then abandon. These are simulation
  parameters. This policy has no measured RTT estimator or fairness guarantee.

## Evidence and limits

In providers run `cargo test --locked --release --features rust handshake::ordered`.
The 64 seeded schedules independently perturb data and ACK events with
10–30 ms delivery delay, one-in-16 loss and one-in-five duplication of
surviving events. Each delivered 128 identities in order exactly once.
A black hole exhausted the four retransmissions. Additional tests cover
invalid ACKs, exhausted numbering, duplicate and out-of-window chunks.

From the repository root run `verus crates/connect/verification/ordered.rs`.
The [proofs](../../crates/connect/verification/ordered.rs) share seventeen
[executable decisions](providers/transport/src/policy.rs) across the
simulation and UDP experiment. They bound issuance, acknowledgement, buffering, release,
selective ACK span, timeout and window changes. Further checks establish that presenting
the same head twice advances at most once and distinct in-window numbers
use distinct slots. The verifier reports thirty-seven verified obligations including
arithmetic assertions. It does not prove the event loop, payload storage,
progress under arbitrary schedules or congestion safety.

## Byte transport over isolated UDP

The [Ruix prototype](providers/src/handshake/network/owned.rs) sends
encrypted records after draft 0 confirmation. The raw fixture handles
opening, request and both authenticated closes. Only the downstream bulk
data and its ACKs use the reliable carrier. Each retry uses a fresh outer
packet number. Data contains type 1, a big-endian u64 chunk index and
1–1,117 bytes. ACKs contain type 2, a big-endian u64 next missing index
and a big-endian u32 bitmap relative to that index. Bit zero must be clear.
Reject ACKs covering unsent positions. Repeat ACKs on duplicate chunks.
This draft 0 trial retains at most 32 chunks on each side, plus record assembly and pending
input. This fixture assumes immediate consumption of complete records.

The sender starts at its configured cap, halves on loss and grows one
chunk per advancing ACK. Retry the head once early when at least three
later chunks are known received. Otherwise use a one-second initial timer,
then smoothed RTT plus four times variation with a 200 ms minimum.
Exclude retransmitted and previously selectively acknowledged samples.
Back off exponentially to 3.2 seconds, with five retries per chunk.
The test also has a 90-second deadline. This is an experimental loss
response with no pacing or demonstrated fairness.

Run `cargo fetch --locked` and `python3 recovery.py` in providers.
The [36 runs](providers/comparison-results.txt) use isolated Linux loopback,
MTU 1,280, 20 Mbit/s and 10 ms delay each way. The two smoltcp builds
use disposable instrumentation. Only the second changes its timeout floor.
Each run checks 64 × 16 KiB and both closes. Drop the first or 400th
downstream datagram over 1,000 bytes after confirmation. Trace values
after @ are milliseconds for TCP and chunk indices for Ruix.

Each cell gives median MiB/s and median worst verified-record gap in ms
over three trials. Timing starts after receipt of the request, includes
the initial wait and ends at the last verified record. The packet counts
also include setup and close. The carriers have different handshakes,
packetization, flow control and congestion policies. Eight records of
application buffering in the TCP harness differ from eight Ruix chunks.

| Carrier | Clean | First lost | 400th lost |
| --- | ---: | ---: | ---: |
| smoltcp stock | 1.633 / 55 | 0.506 / 1096 | 1.521 / 68 |
| smoltcp 200 ms | 1.636 / 55 | 0.854 / 296 | 1.541 / 68 |
| Ruix 8 | 0.394 / 42 | 0.388 / 75 | 0.389 / 64 |
| Ruix 32 | 1.276 / 18 | 1.222 / 37 | 1.222 / 30 |

The larger window held 35,744 payload bytes at most, still below the
50,000 bytes implied by the configured rate and nominal RTT. It improved
clean throughput by 3.24×. Both Ruix settings used early retransmission
in every loss trial. The TCP builds retained the clean throughput lead.
The short gaps warrant more work on Ruix. Keep smoltcp as a reference.

Next test paced sending, competing streams, burst loss, changing delay,
a stalled consumer and independent endpoints. The current harness shares
a process, knows the expected record size and resets raw batch accounting
after draining ACKs. Reliable setup, cancellation and teardown remain open.
These measurements do not cover draft 1, Android or an Internet path.

The [Draft 1 session experiment](session.md) extends this carrier to
64 slots, including the top selective ACK bit. The earlier comparison
used the original 32-slot implementation. The shared receiver now has
64 physical slots even when the sender is capped at eight or 32.

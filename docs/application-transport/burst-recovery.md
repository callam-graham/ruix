# Selective recovery and sharing with TCP

Deployment of ruix-connect is deferred until at least Ruix 1.0. The
[transport library](providers/transport/README.md) is a dependency-free
Rust crate inside the provider research workspace. The independent peers,
the paired UDP simulation and the ordered proof harness use the extracted
code. Only the provider tests depend on this crate. Session establishment,
wire framing, authentication, sockets and scheduling remain outside it.

## Recovery policy

The [sender](providers/transport/src/lib.rs) retains a bounded flight of
immutable frames. ACKs report the first gap and a 64-bit receipt bitmap.
The receiver releases contiguous data only. An ACK cannot move the first
gap onto a chunk already reported received. The timer can always retry
an unacknowledged head after its deadline, up to the retry limit.

Use `PEERS_CONTROLLER=adaptive` with one of these `PEERS_RECOVERY` settings.

* `head` retains the original adaptive policy. It repairs only the first gap.
* `selective` scans the queue backwards, counting later receipts. The
  earliest unreceived chunk with at least three later receipts can be
  retransmitted once early, even if another gap precedes it. Retries
  consume pacing slots. The sender can repair a burst before a cumulative
  ACK advances. Retransmitting uses a new outer packet number.
* `bounded` also limits growth to one chunk per advancing RTT decision
  for 16 decisions after each retry. It still permits window reductions.
  This is a lab parameter. The older head mode remains the adaptive default.

## Burst experiment

Run `python3 bursts.py` in [providers](providers). Each independent pair
verifies 1 MiB and both closes under the shared 20 Mbit/s queue and
10 ms delay per direction. The sender suppresses consecutive initial
data packets starting at chunk 400. The harness checks the exact erased
indices. [All 27 runs](providers/burst-results.txt) completed.

Median worst wait between verified records in ms over three trials,
including startup. These gaps measure delivery interruptions. They include
record assembly and verification time.

| Erased | Head | Selective | Bounded |
| ---: | ---: | ---: | ---: |
| 1 | 50 | 50 | 50 |
| 4 | 94 | 50 | 50 |
| 8 | 175 | 50 | 50 |

## Sharing experiment

Run `python3 congestion.py --long` in providers with Linux namespaces,
ip and tc. Use the [split queues](congestion.md) and GSO limits from the
previous trial. Each transfer verifies 24 MiB. A Linux TCP stream starts
after 1 or 3 MiB and competes for ten seconds. The driver checks that
the Ruix transfer spans that interval. The parent samples both byte
counts in the same interval. Jain's two-flow index is
`(x + y)^2 / (2 * (x^2 + y^2))`, with 1 indicating equal rates.
An equal split can still underuse the link. Retry counts and the longest
delivery gap cover the entire transfer. Queue drops include TCP.
Two namespaces can run concurrently on the same host. The start offsets
are separate scenarios, with only one observation per combination.

[All 18 transfers](providers/fairness-results.txt) completed. Cells show
mean Ruix / TCP throughput in MiB/s during contention across both start
offsets. Delay is per direction.

| Mbit/s | Delay ms | Packets | Head | Selective | Bounded |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 20 | 10 | 40 | 0.54 / 0.58 | 1.45 / 0.13 | 1.47 / 0.50 |
| 8 | 5 | 40 | 0.46 / 0.40 | 0.53 / 0.33 | 0.44 / 0.43 |
| 20 | 30 | 80 | 0.93 / 1.18 | 0.95 / 1.18 | 0.92 / 1.17 |

The shallow 20 Mbit/s queue exposed the largest tradeoff. Selective
repair let Ruix dominate. Limiting growth restored much of TCP's rate
while retaining Ruix throughput. Bounded trials retried 164 and 171
chunks, compared with 641 and 563 for unrestricted selective repair.
The head-only mode shared this link more evenly. Keep bounded recovery
as a candidate and repeat with different competing streams and random
loss before choosing a default. These Linux results do not cover mobile
radio behavior or establish fairness across networks.

## Verification

Run `cargo test --locked -p ruix-transport` in providers. The public API
tests cover all 2,048 twelve-position receipt patterns with the head
missing, a 58-chunk gap, admission bounds and contradictory ACKs. From
the repository root run `verus crates/connect/verification/ordered.rs`.
The 36 verified items include the shared repair predicate and bounds on
growth. The checks assume correct caller state, including the count of
later receipts. They do not prove the queue scan, clocks, cryptographic
security or fairness.

## Random delay and loss

Run `python3 congestion.py --impaired` in providers. The [12 trials](providers/impairment-results.txt)
use a 24 MiB stream, 20 Mbit/s per direction, a 40-packet queue and
10 ms delay each way. After 1 MiB, change both queues and start a
ten-second Linux TCP transfer. Keep the impairments through close.
The three settings are 0.2% random loss, 0.5 ms jitter and both together.
Jitter can reorder datagrams. Forward seeds are 17 and 41, reverse seeds
18 and 42. Scheduling and packet order vary even with fixed seeds.
Setup precedes the impairments. The experiment measures established streams.

Guarded mode permits at most one additional chunk on alternating window
decisions during the 16 rounds following a retry. It preserves decreases.
Bounded mode permits one additional chunk each round. Both use selective
repair. All transfers completed. Arithmetic means over six trials per mode
follow. Concurrent rates and Jain's index cover the overlap. Retries and
completion times cover the full transfer through the last verified record.

| Mode | Ruix MiB/s | TCP MiB/s | Jain | Retries | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: |
| Bounded | 1.092 | 0.816 | 0.969 | 191.7 | 20.21 |
| Guarded | 1.060 | 0.806 | 0.976 | 225.8 | 21.49 |

Guarded mode took longer and retried more chunks in every pair. The small
improvement in average fairness came without a gain in average TCP rate.
Keep it experimental. Two seeds and one competing flow per run give weak
evidence for generalizing. Next, trace the time from gap detection to
delivery of reordered chunks before tuning the repair threshold. Use
multiple competitors and asymmetric paths to check sharing.

The matrix used the controller build before the [peer lifecycle changes](peer-review.md).
The separate control regressions below that review exercise the updated build.

# Draft 1 adaptive congestion experiment

The [previous test](peers.md) found a starvation case. TCP filled the
queue. Each elevated round-trip time (RTT) triggered another reduction,
even when delay had stopped rising. The Ruix window could remain at one
chunk while the link was busy.

## Candidate rule

Set `PEERS_CONTROLLER=adaptive` in the [peer lab](providers/peers.py).
The [sender](providers/src/handshake/network/owned/peers.rs) keeps
the eight-chunk start, 64-chunk ceiling and RTT-based pacing. An advancing
cumulative ACK can change the window at most once per smoothed RTT.
Delay is high above 130% of the minimum observed RTT and rising above
120% of the previous decision sample.

* When high and rising, reduce the window to seven eighths, minimum one.
* When high and stable or falling, probe with two more chunks. At lower
  delay add half the window rounded down plus one. Cap both at 64.
* Halve on the first loss in an outstanding flight. Record the next
  unsent index and avoid cutting again for other gaps below it. A lost
  retransmission still cuts the window. Hold through the next adjustment
  after a retry. The older controller halved for each individual gap.

These thresholds are experimental. The legacy controller remains the
default. Both use the same authenticated framing and transport limits.

## Separate directional queues

Run `python3 congestion.py` from the providers directory on Linux with
unprivileged user and network namespaces, ip, tc, netem, prio and u32.
The [driver](providers/congestion.py) uses fresh namespaces and limits
loopback GSO to one segment and 1,280 bytes to keep large TCP batches
from distorting packet limits. Traffic to both receivers shares one
netem queue. Reverse traffic uses a second. The parent checks byte counts
in both. The configured delay and rate apply per direction. Two separate
namespaces can run concurrently on the same host.

Each [row](providers/congestion-results.txt) represents one 8 MiB download.
TCP starts after 1 MiB and runs for five seconds. The following rates
are measured over that same five-second interval in MiB/s. The gap
column gives each controller's longest wait in ms over the full download.

| Mbit/s | One-way ms | Queue packets | Legacy Ruix / TCP | Adaptive Ruix / TCP | Gap legacy / adaptive |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 20 | 10 | 160 | 0.097 / 2.156 | 0.853 / 1.333 | 1380 / 50 |
| 20 | 10 | 40 | 0.328 / 0.911 | 0.509 / 0.642 | 141 / 112 |
| 8 | 5 | 40 | 0.037 / 0.861 | 0.544 / 0.305 | 805 / 79 |
| 20 | 30 | 80 | 0.922 / 1.141 | 0.925 / 1.141 | 148 / 149 |

The shallow 20 Mbit/s queue is a warning. Adaptive Ruix retried 264
chunks versus 237, with 417 versus 407 forward queue drops across both
flows. The two rates summed to less with the candidate. On the 8 Mbit/s
link Ruix took more bandwidth than TCP. The longer-delay pair barely
changed. Each profile needs repeated trials. Window and RTT telemetry
samples adjustment decisions only. Legacy reports 64 and zero when no
delay cut fires. Queue drops include TCP packets.

## Verification boundary

Run `verus crates/connect/verification/ordered.rs` from the root. The
[shared functions](providers/transport/src/policy.rs) cover window
bounds, recovery and shutdown. The independent server only initiates
close once input is done or cancelled and both pending and outstanding
queues are empty. It aborts an incomplete close at five seconds or
earlier on retry exhaustion. It retains duplicate handling for 1.1
seconds after peer closure. The proof assumes accurate caller state
and timers. It does not verify scheduling, throughput or fairness.

## Original shared-queue regression

Run `PEERS_CONTROLLER=adaptive PEERS_CONTINUOUS=1 python3 peers.py`.
This retains the previous single 20 Mbit/s loopback queue and default
aggregation. TCP runs from 1 MiB until Ruix reaches 7 MiB. All three
[8 MiB runs](providers/sustained-peer-results.txt) completed in 15.133,
15.972 and 19.341 seconds to the last verified record. Both closes
also succeeded. The earlier legacy run exhausted 90 seconds. Median
concurrent rates were 0.413 MiB/s for Ruix and 1.703 MiB/s for TCP.
The previous timeout was avoided in these trials. TCP still dominated.

Run `PEERS_CONTROLLER=adaptive python3 peers.py` for the
[control and rate regressions](providers/adaptive-results.txt).
All ten completed, including delayed duplicates and the lost final
receipt. The next experiment should isolate retransmission bursts on
shallow queues and compare multiple runs with independent start times.

The [recovery follow-up](burst-recovery.md) compares the original single-gap
repair rule with two selective modes using longer transfers.

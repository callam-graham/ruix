# Reordering on the hybrid stream

Keep the stock smoltcp timer and the 64-packet replay window. Smaller
receive buffers helped on this path but did not reliably avoid long pauses.
There is no basis yet for a fork or a production selection.

## What the receiver observed

The [runner](delivery/reorder.py) uses the isolated hybrid TLS fixture,
smoltcp 0.14.0 and Linux netem on loopback with MTU 1280, 20 ms one way,
20 Mbit/s, seeds 41–43. The second path adds netem reorder 2%. That is
a scheduler setting, not the fraction of packets arriving late. Both
directions share the qdisc. No explicit loss was configured. This is a
single-host experiment with variable scheduling, not a WAN prediction.

The diagnostic counts authenticated arrivals below the high-water mark
that were accepted, separately from rejected frames in each direction.
Only in the lab with ORDER_STATS set, it rechecks rejected frames for
matching context, valid MAC and a distance of at least 64. All rejections
in these runs met those conditions. None reentered TCP. A unit test covers
distances 63 and 64, duplicate and bad tag. Authentication cannot tell
a delayed original from a replay. No replay rule should be relaxed based
on these counts.

TCP flow control limits outstanding **bytes**. The outer counter advances
for each datagram, including ACKs and retransmissions. Even four 16,406-byte
records of receive storage cannot bound packet displacement to 63. A late
discard looks like loss to TCP. The counts do not establish which individual
discards caused timeouts or rule out queue drops and TCP recovery effects.

## Results

Each row covers three byte-checked transfers per path. Rates are median
application MiB/s. Last three columns are the worst gap, total late rejects
in both directions and total playback deadline misses on the reordered path.
Playback starts with 500 ms credit and budgets 32 ms per 16 KiB record,
resetting the deadline on a miss. A gap can drain credit without a miss.
All clean runs had zero misses and zero rejects.

| Transfer and setting | Clean | Reordered | Gap ms | Rejects | Misses |
|---|---:|---:|---:|---:|---:|
| 512 KiB Reno | 1.030 | 0.231 | 1283 | 64 | 8 |
| 512 KiB Cubic | 1.030 | 0.283 | 1291 | 81 | 5 |
| 512 KiB Reno, 5 ms delayed ACK | 0.898 | 0.231 | 1270 | 95 | 19 |
| 512 KiB Reno, both buffers 4 | 0.879 | 0.919 | 105 | 0 | 0 |
| 512 KiB Reno, receive 4 | 0.919 | 0.943 | 105 | 0 | 0 |
| 4 MiB Reno | 1.422 | 0.248 | 1352 | 739 | 67 |
| 4 MiB Reno, receive 4 | 1.183 | 0.502 | 1280 | 316 | 38 |

Default here means eight records per socket buffer, immediate ACK and
Nagle disabled on both hosts. The [short runs](delivery/reorder-results.txt)
motivated a [longer check](delivery/reorder-long.txt). For receive 4 the
three long reordered rates ranged from 0.295 to 1.294 MiB/s. One run had
all 38 misses. The apparent improvement is too variable to ship.

From this directory run `cd delivery`, then `python3 reorder.py` and
`python3 reorder.py --long`. Requires Linux user and network namespaces,
ip, tc with seeded netem and hybrid OpenSSL. The final five trace columns
describe data segments, small segments, total payload bytes, repeated bytes
and time to first repeat in ms (zero if absent).

## Upstream options

[Socket controls](https://docs.rs/smoltcp/0.14.0/smoltcp/socket/tcp/struct.Socket.html)
cover congestion control, ACK delay, Nagle and buffer selection.
The inactivity timeout does not tune the retransmission minimum.
Keep the [timer patch](stress.md) out of the dependency. Next compare
bounded transmit pacing with the stock implementation, recording per-packet
displacement and recovery events on long, shared and clean paths. Require
no additional unbounded queue, no replay change and acceptable clean-path
cost. A reproducible upstream report should separate plain TCP behavior
from losses introduced by the outer gate.

## Bounded pacing follow-up

Run `python3 reorder.py --pace` for the [24 verified 4 MiB transfers](delivery/pace-results.txt).
Both endpoints use Reno and eight-record buffers. The paced driver grants
at most one independent transmit token that produces a packet per host per
turn. It defers additional sends inside TCP, with no extra queue. Ingress
can still trigger replies. Each turn sleeps 250 microseconds after polling.
This is burst control, not a precise link-rate or bandwidth estimator.

| Path | Stock median MiB/s | Paced median MiB/s | Stock / paced worst gap ms | Stock / paced misses |
|---|---:|---:|---:|---:|
| Clean | 1.423 | 1.700 | 105 / 105 | 0 / 0 |
| Two concurrent streams, same 20 Mbit/s link, per stream | 0.847 | 0.884 | 110 / 109 | 0 / 0 |
| Reorder 2% | 0.278 | 0.733 | 1353 / 1207 | 52 / 16 |

Late authenticated rejects on reordered runs fell from 786 to 38 across
three seeds. All three paced runs still missed deadlines. Retain pacing
as an opt-in experiment. The shared pairs used identical settings and
started in separate processes without a start barrier. This does not
establish fairness against other transports. The fixed per-turn bound can
cap fast links. Next measure adaptive pacing at multiple rates and RTTs,
including competing flows, before considering a default. No timer, replay
window or upstream source changes were needed.

## Adaptive burst limits

Run `python3 reorder.py --adaptive` for the [27 raw observations](delivery/adaptive-results.txt).
Each path has three 4 MiB transfers per mode, using the same hybrid TLS
fixture, Reno, eight-record buffers and seeds 41–43. The fixed mode allows
one independent emission per host turn. The adaptive mode starts at one.
It measures the decrease in TCP send queue bytes across each poll and
updates the limit at intervals of at least 50 ms. This approximates
acknowledged delivery during a healthy transfer. It never reads the
configured link rate.

At a limit of N packets per turn, increase by one if the measured rate
reaches N times 2.5 MB/s. Decrease by one if it falls below (N−1) times
1.8 MB/s. These experimental thresholds use decimal bytes. The gap
between thresholds limits oscillation. Stay within one to four packets.
Ingress replies bypass the limit. No additional queue or timer change.
The final column in the raw data reports the peak server limit, with
zero for uncapped. Each cell below gives median MiB/s, worst gap in ms
and total playback misses.

| Simulated path | Stock | Fixed | Adaptive |
|---|---:|---:|---:|
| 100 Mbit/s, 10 ms RTT | 6.889 / 27 / 0 | 3.095 / 28 / 0 | 7.671 / 28 / 0 |
| 10 Mbit/s, 80 ms RTT | 0.712 / 209 / 0 | 0.793 / 209 / 0 | 0.803 / 209 / 0 |
| 20 Mbit/s, 40 ms RTT, 2% reorder | 0.270 / 1301 / 82 | 0.653 / 1185 / 18 | 1.264 / 1228 / 1 |

All fast trials reached four, recovering the fixed mode's throughput loss.
All slow trials peaked at two. Reordered adaptive peaks
were 1, 1 and 2. The first two used the same server limit as fixed
pacing, so their higher rates cannot be attributed to increasing the
limit. Polling overhead and scheduling can change the packet ordering.
The third still saw a 1.228 second gap. Retain adaptive mode as a
research candidate. Randomize trial order and test mid-stream rate
changes and competing flows before drawing conclusions about fairness
or choosing a default. These measurements are independent of the
[test-only controller](../../crates/connect/src/draft/mod.rs).

## Changing capacity and competing streams

Run `python3 changing.py` in delivery. The [runner](delivery/changing.py)
uses the isolated hybrid fixture with eight-record buffers, a 1280-byte
MTU and 10 ms delay per direction. A pipe releases one or two processes
together. Linux netem starts at 40 Mbit/s, changes to 8 Mbit/s at 450 ms
and returns to 40 Mbit/s at 1350 ms. Every job was still running at both
changes. The [27 observations](delivery/changing-results.txt) include
elapsed milliseconds at completion of each qdisc change. Seeds 41–43
shuffle trial and launch order. They do not control OS scheduling.

| 4 MiB stream | Median MiB/s alone | Worst gap ms alone |
|---|---:|---:|
| Reno | 1.926 | 53 |
| One-packet limit | 1.893 | 53 |
| Adaptive | 2.064 | 53 |

Across nine paired trials the slower stream achieved at least 49.5% of
the sum of the two whole-transfer rates. The worst gap was 160 ms. No
transfer missed a playback deadline or repeated payload. Adaptive peaked
at two packets alone and against stock Reno, and one against fixed or
adaptive peers. All three modes still use the same smoltcp Reno stack.

These aggregate rates include different proportions of the low-rate
interval for the solo and shared runs. They cannot establish instantaneous
fairness, response time to a rate change or fairness against kernel TCP.
The gate synchronizes launch, not the first payload. No reordering or loss
was configured. Keep adaptation experimental given the previous stalls.
Measure delivery and burst size per interval on longer, impaired paths next.

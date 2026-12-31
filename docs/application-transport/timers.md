# Why some delivery gaps last a second

The pinned smoltcp 0.14.0 TCP implementation starts with a one-second
retransmission timeout and clamps computed timeouts to at least one second.
A sender that gets enough duplicate acknowledgments can retransmit sooner.
When it has to wait for its timer, the floor matters.

[The experiment](delivery/timers.py) changes only RTTE_MIN_RTO in a
temporary source copy from 1,000 to 200 ms. Both builds retain the original
initial timeout, RTT estimator, backoff and Reno congestion control. Cargo
uses the locked registry checkout for the stock build and a temporary path
override for the second. Neither the installed source nor the research
lockfile changes. From the delivery directory run `cargo fetch --locked`
then `python3 timers.py` with the [Linux prerequisites](embedded.md).

## Results

[24 transfers](delivery/timer-results.txt) verified all records. Each cell
gives median MiB/s and worst gap in milliseconds across three trials. Each
run used eight records of buffering, 40 ms nominal RTT and the previous
Noise fixture. The first three cases transfer 512 KiB at 20 Mbit/s.

| Case | Stock | Experimental |
|---|---:|---:|
| Clean | 1.051 / 104 | 1.052 / 104 |
| First full data segment dropped | 0.504 / 187 | 0.504 / 187 |
| Same drop with Nagle enabled | 0.210 / 1226 | 0.317 / 425 |
| 4 MiB at 8 Mbit/s with 0.5% random loss | 0.370 / 1277 | 0.471 / 327 |

The controlled loss discarded the first downstream datagram over 1,000
bytes after confirmation. With Nagle off, both builds first repeated data
at 42 ms. With Nagle on, that moved from 1,000 to 200 ms in every trial.
Exactly 1,096 stream bytes were repeated in each controlled loss case.
This isolates a timer-dependent delay. The controlled case still missed
nine playback deadlines with the lower floor. The random-loss runs missed
10, 15 and 25 deadlines at stock settings and 1, 20 and 0 with the change.
Loss patterns differ. First repeat time in those runs includes time before
the first loss and cannot be read as a timeout.

Keep the stock dependency. [RFC 6298 section 2.4](https://www.rfc-editor.org/rfc/rfc6298#section-2)
recommends a one-second minimum. Lowering it can lead to unnecessary
retransmissions under variable delay. Test reordering, jitter, long RTTs,
competing flows and spurious repeats before considering a change. Prefer
a supported recovery mechanism over a private fork. No performance
measurement here uses the new in-memory hybrid integration fixture.

# Draft 0 over an authenticated smoltcp flow

Run `python3 integrated.py` in [providers](providers) on Linux with
unprivileged namespaces, ip and tc netem. The optional integrated feature
pins smoltcp 0.14.0 with defaults off and only std, IP medium, IPv4, TCP
and Reno selected. The [host](delivery/src/host.rs) and [flow filter](delivery/src/flow.rs)
are shared source files with the independent delivery lab. Neither workspace
depends on the other as a Cargo package. No production feature was added.

## What changed

The [driver](providers/src/handshake/network/integrated.rs) carries the
TCP SYN, all acknowledgements, four handshake flights, request, encrypted
records, retransmissions and both authenticated closes over connected UDP
sockets in an isolated loopback namespace. The draft MAC covers each
embedded IP packet in a fresh directional envelope. The client reserves
its session before sending. The server requires a valid envelope, fresh
packet number, allowed flow and bare SYN before committing the session
and constructing its TCP host. Invalid tags and a stale session both left
the server absent and its UDP send count zero. These are process assertions.
The separate raw datagram capture does not observe this integrated test.

The lab uses an OS seed for each host. It keeps the one-for-one server
reply cap through Finished, including TCP ACKs. The first design aborted
when an ACK consumed the last bytes needed for a reply. Pending segments
now wait for more credit, with a maximum of eight retained at turn end.
A missing first large server reply can still exhaust credit. In the
control run the ten-second deadline expired with the session consumed.

In the retry experiment the client caches one full M1 TCP segment. At
750 and 1,500 ms from startup it may send that same segment inside a new
authenticated envelope while confirmation is pending. The server earns
credit for newly received bytes. TCP handles duplicate sequence numbers.
The inner transcript is unchanged. This recovered the server loss in
1,085 ms and a lost client segment in 814 ms. This is an experimental
carrier policy. Test more loss positions, long RTTs, rate limits, retry
timing, address validation and resource use before adopting it.

## Local streaming measurements

[Raw results](providers/integrated-results.txt) are single runs. The two
loss probes during the handshake verify eight records each. Full runs
verify 512 successive 16 KiB records, an 8 MiB synthetic stream, with up
to eight outstanding. Timing starts after the authenticated request and
ends after the last data record. Gap measures time between verified records,
including startup. A gap of at least 250 ms is counted separately. No
codec, playback buffer or disk read is simulated.

| Path | MiB/s | Largest gap (ms) | Gaps ≥250 ms | CPU seconds | Peak RSS (KiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Steady | 1.803 | 55 | 0 | 0.156 | 3848 |
| One downstream packet dropped | 1.338 | 1096 | 1 | 0.202 | 4316 |
| Changing rate | 2.224 | 53 | 0 | 0.169 | 3900 |
| Shared A | 0.902 | 55 | 0 | 0.224 | 3876 |
| Shared B | 0.901 | 59 | 0 | 0.226 | 3840 |

Netem applied 10 ms each way and a shared 20 Mbit/s rate. The changing
case went from 40 to 8 at 0.7 seconds and back to 40 at 2.3 seconds.
Shared runs use two concurrent processes on one queue. Each process
contains both endpoints and its own synthetic grant. CPU from wait4 and
peak resident memory from /proc/self/status cover the whole process.
These are neither phone measurements nor a multi-user server test.
The driver knows flight sizes and uses fixed record sizes, fixed peers
and a synthetic grant. It has no dynamic registry or public listener.
The outstanding storage and review requirements still apply.

## Carrier ownership decision

Keep an unmodified, pinned baseline and a replaceable carrier boundary.
The long first-loss gap warrants a controlled comparison. It does not
identify a defect in upstream TCP. Isolate startup loss from midstream
loss, pacing, congestion window and retransmission timer effects first.

| Candidate | What Ruix maintains | Evidence needed to choose it |
| --- | --- | --- |
| Pinned upstream | Feature selection, authenticated boundary, pacing, tests, updates | Sustained goodput, bounded resources, acceptable tail gaps and timely upstream fixes |
| Small downstream fork | All of the above plus patch provenance, merge review, security backports and differential testing | A reproducible improvement requiring an internal change, with a narrow diff that survives upstream updates |
| Ruix implementation | Wire parser, connection state, sequence arithmetic, ACKs, reassembly, loss recovery, congestion control, timers, resource limits and review | Independent interoperability and review, executable proofs and equivalent stress coverage under the same budgets |

For a fork, start from the [reviewed archive and revision](review.md),
keep a pristine control, record patch hashes and the upstream base, and
run both through the same packet schedules and corrected advisory inventory.
Keep an owner for upstream monitoring even if a local patch changes the
crate identity. Prefer a reversible recipe patch for one change. No fork
has been published or selected.

For a replacement, first extract a small pure Rust model of ordered
delivery, outstanding ranges, duplicate handling and timers. Verify bounded
memory, no duplicate release and monotonic acknowledgements in Verus.
Keep the grant, envelope and record layers outside it. Decide explicitly
whether to support [TCP semantics](https://www.rfc-editor.org/rfc/rfc9293)
or a separate Ruix-only reliable stream. A private protocol could omit
IP parsing but still needs congestion control, loss recovery and independent
review. Compare malformed inputs, clock jumps, wraparound, cancellation,
loss bursts, reordered ACKs, fairness, CPU and memory on both Linux and
Android before promotion. See [counter alternatives](rollback.md#can-android-omit-the-session-counter).

## Recovery diagnosis

Run `cargo fetch --locked` and `python3 recovery.py` in providers.
The [experiment](providers/recovery.py) makes temporary copies from the
pinned smoltcp 0.14.0 archive, instruments the timeout and fast retransmit
branches in both, and changes only RTTE_MIN_RTO in the second. The initial
timeout remains 1,000 ms. Both builds use the same integrated draft and
Reno configuration. Nothing edits the registry source or the project pin.

The [18 trials](providers/recovery-results.txt) each verified 1 MiB and
both closes on an isolated 20 Mbit/s, 10 ms one-way path. Loss discards
one downstream datagram over 1,000 bytes after confirmation, either the
first or the 400th. The table shows the median largest gap between verified
records, including time to the first record, across three trials. Trace
timestamps are elapsed milliseconds from the start of the integrated
exchange, so they have a different origin from the gap measurement.

| Loss position | Stock floor | 200 ms floor | Recovery trace |
| --- | ---: | ---: | --- |
| None | 55 ms | 56 ms | Neither branch fired |
| First | 1,095 ms | 296 ms | Timeout in all six trials |
| 400th | 69 ms | 69 ms | Fast retransmit in all six, followed by a timeout in one stock run |

The early gap tracked the change in the timer floor almost exactly. This
diagnoses the immediate delay. The trace does not establish why the sender
did not take the fast path. The stock midstream outlier reached 1,070 ms.
Keep the stock baseline. A smaller floor is a candidate downstream patch
for further trials. [RFC 6298 §2.4](https://www.rfc-editor.org/rfc/rfc6298#section-2)
recommends rounding computed timeouts up to one second. Measure spurious
retransmissions under changing RTT, jitter, burst loss and contention before
accepting that deviation. Compare the [ordered stream model](ordered.md)
under identical schedules once it has a real carrier.

The [byte comparison](ordered.md#byte-transport-over-isolated-udp) now
includes two bounded Ruix windows alongside both smoltcp builds.

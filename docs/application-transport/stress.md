# Transport stress and hybrid integration

Keep the stock timer. A 200 ms minimum helped on the reordering path but
triggered repeated data on a shared link with no configured loss. Keep
smoltcp and the hybrid TLS profile in research pending the
[code and dependency review gates](review.md).

## Recovery under changing conditions

The [stress runner](delivery/stress.py) reuses the [temporary builds](timers.md)
and earlier Noise carrier with eight records buffered. It tested three
trials of each timer on each path. Every process verified 512 KiB in 32
records. Each shared trial started two connections on the same shaped
loopback link. Cells give median per-stream MiB/s and longest gap in ms.
The [30 individual observations](delivery/stress-results.txt) include
retransmitted payload bytes and late playback records.

| Linux netem path | Stock 1,000 ms | Experimental 200 ms |
|---|---:|---:|
| 25 ms one-way, 5 ms normal jitter, 20 Mbit/s | 0.831 / 147 | 0.837 / 137 |
| 20 ms one-way, 2% reorder, 20 Mbit/s | 0.275 / 1245 | 0.419 / 403 |
| 90 ms one-way, 20 Mbit/s | 0.322 / 454 | 0.322 / 455 |
| Two streams, 20 ms one-way, 8 Mbit/s shared | 0.353 / 200 | 0.264 / 424 |

In the shared case, all six shorter-timer streams repeated 128,088 payload
bytes each and together missed 33 deadlines. Stock repeated zero and
missed zero. At 180 ms nominal RTT both configurations missed nine deadlines
in total. A shorter timer cannot address that startup and throughput issue.
Reordering is still unresolved. Random schedules differ and this small
sample does not predict Wi-Fi or WAN performance. The stress measurements
preceded the driver's 64-receive scheduling cap. The cap was present for
the subsequent hybrid measurements.

## Authenticated frames carrying embedded TCP

The [separate delivery binary](delivery/src/hybrid.rs) compiles the same
test envelope, HKDF encoding and controller decisions as the [in-memory
profile](../../crates/connect/HYBRID.md). The lab uses its own OpenSSL memory
pipes and synthetic credentials. The ruix-connect private adapter remains
in memory. There is no public listener or dependency from ruix-connect on
the lab.

The outer cap is 1,200 bytes. Each authenticated synthetic IP packet has
1,126 bytes available after the header and tag. Only a matching inner flow
can construct a server host. Both ends use Reno. The embedded stream
exchanges the constrained TLS handshake, protected acknowledgment and
request, then 32 verified 16 KiB server records. The harness knows the
expected message boundaries. These tests exercise one preselected grant
and session per process. They do not test cross-run replay, initial grant
lookup, address validation, steady-state independent processes or live
revocation. Test keys must never leave this fixture.

[All 12 trials](delivery/hybrid-results.txt) completed with stock smoltcp.
At 20 Mbit/s, 40 ms nominal RTT, median throughput was 1.030 MiB/s clean
and 0.505 after one deliberate downstream loss. With the jitter settings
above it was 0.811. None missed playback deadlines. With reordering all
three missed deadlines, median throughput fell to 0.283 and the maximum
gap was 1,265 ms. Timing starts after confirmation. The playback model
has 500 ms of startup credit. The negative unit tests also exercise wrong
direction, replay, invalid tags, out-of-scope authenticated packets and
oversize input without initiating server TCP or advancing the durable floor
for rejected openings. They do not establish silence at a real router.

## Reproduce

From the repository checkout in the delivery directory, use Linux with
unprivileged user and network namespaces, iproute2 and netem including its
normal distribution table, Python 3.11+, Rust and hybrid-capable OpenSSL.
The shared source includes require the full checkout.

```sh
cargo fetch --locked
python3 assure.py
cargo test --locked --no-default-features --features tls,smoltcp --bin compare
python3 stress.py
python3 hybrid.py
python3 ownership.py
```

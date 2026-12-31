# WireGuard, buffer size and loss recovery

Keep eight records per TCP buffer in the streaming experiment. The smaller
buffers save memory at a measurable cost. Address long delivery gaps before
selecting a carrier. Neither path sustained every simulated playback
deadline under loss.

## Sustained delivery

[All 24 measured runs](delivery/sustained-results.txt) verified 256 encrypted
16 KiB records (4 MiB). Each cell gives median MiB/s and the longest observed
gap in milliseconds across three runs. Both paths have 40 ms nominal RTT.

| Carrier | 20 Mbit/s clean | 8 Mbit/s with 0.5% loss per traversal |
|---|---:|---:|
| Linux TCP over kernel WireGuard | 1.790 / 64 | 0.380 / 126 |
| Embedded Reno, eight records | 1.459 / 104 | 0.427 / 1083 |
| Embedded Reno, four records | 1.128 / 104 | 0.314 / 1173 |
| Embedded Reno, two records | 0.562 / 104 | 0.287 / 1250 |

The eight-record configuration reached 81.5% of WireGuard's clean median.
Random drops differed and there were only three runs per cell. The loss
results do not establish a throughput winner. A stream can miss many
deadlines by small amounts or stall less frequently for a whole second.
The [playback probe](carriers.md) counts late records with 500 ms startup
credit. It does not measure real player behavior.

[The runner](delivery/sustained.py) creates two kernel WireGuard interfaces
with disposable keys and a preshared key. Their UDP sockets share a shaped
loopback namespace. Each interface moves into its own otherwise isolated
namespace before TCP connects. Only the peers' synthetic /32 addresses are
allowed. The Rust driver inherits connected sockets and exchanges the same
hybrid Noise fixture records used in [embedded TCP](embedded.md). Setup is
excluded. Both paths use outer MTU 1280, inner MTU 1136 and up to eight
outstanding application records. Linux socket buffer requests are 512 KiB
to accommodate the single-threaded burst. Kernel limits and congestion
control differ from smoltcp. WireGuard packet and queue counts are unmeasured.
This measures useful delivery through two complete lab paths on one Linux
7.3.11 host. It cannot establish raw tunnel limits, phone performance or
production security. The proposed 74-byte frame remains separate.

An initial run stopped during a WireGuard transfer without preserving the
child diagnostic. A retry hit a reused port. The runner now reports stderr,
uses distinct ports and requests explicit socket buffers. All six WireGuard
measurements were rerun together. The last three embedded loss runs were
resumed separately. Results combine these batches. Earlier WireGuard runs
used different socket settings and are excluded.

## Footprint and recovery

Two TCP buffers per endpoint reserve 262,400, 131,200 or 65,600 bytes at
depths eight, four or two. This excludes socket structures, application
records, temporary packets and the other endpoint. Four records saved
128.125 KiB per endpoint while reducing clean throughput by 23% relative
to eight. The stripped Linux comparison binary grew from 720,792 to 779,704
bytes with the optional embedded stack, both controllers and instrumentation.
This 58,912-byte difference measures the harness build, not total runtime
memory or an Android release.

[Sequence traces](delivery/recovery-results.txt) track outgoing server TCP
payload ranges after confirmation on 512 KiB transfers. The driver checks
unique bytes against 32 ciphertexts. Dropping the first downstream datagram
over 1,000 bytes repeated just 1,096 payload bytes at each depth. At depth
eight, data segments under 512 bytes rose from 3 to 889 and total datagrams
from 981 to 2,572. The first repeated sequence appeared 42 ms after streaming
began. Enabling Nagle eliminated the tiny segments but the first repeat
arrived at 1,000 ms and delivery stalled. These are single controlled runs.
Next trace ACK timing and sender window changes during sustained loss and
test bounded write batching with prompt recovery. Preserve congestion control.

## Repeat

From the delivery directory on Linux x86-64 with Python 3.12+, unprivileged
user and network namespaces, kernel WireGuard, wg, ip, tc with netem,
Cargo and strip, run

```sh
python3 sustained.py
python3 recovery.py
```

Optional PROFILE (clean or loss), MODES (comma-separated wg,reno8,reno4,reno2)
and TRIAL (1 through 3) select subsets of the sustained matrix. The trace
runner targets x86_64-unknown-linux-gnu. Use disposable synthetic keys only.

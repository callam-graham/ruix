# TCP inside authenticated datagrams

Keep embedded TCP as a research candidate. KCP's simplicity was attractive,
and part of its earlier performance gap came from the driver. Neither
implementation handled the lossy workload consistently enough for selection.

## What changed

The [same harness](delivery/carriers.py) runs three trials per configuration
on isolated Linux loopback. See [the original method](carriers.md) for netem,
synthetic playback, eight outstanding records and the Linux TCP control.
All 42 additional transfers verified every encrypted record. Application
throughput below is median MiB/s after confirmation. The original columns
come from the previous experiment, with the same shaping parameters.

| Payload and path | Original KCP | Immediate KCP | Reno | CUBIC | Direct Linux TCP |
|---|---:|---:|---:|---:|---:|
| 512 KiB, 2 ms | 0.520 | 7.071 | 22.942 | 23.225 | 8.115 |
| 512 KiB, 40 ms, 20 Mbit/s | 0.158 | 0.509 | 1.052 | 1.051 | 1.193 |
| 512 KiB, 40 ms, 8 Mbit/s, 0.5% loss | 0.136 | 0.252 | 0.243 | 0.337 | 0.614 |
| 4 MiB, 40 ms, 20 Mbit/s | 0.341 | 0.753 | 1.459 | 1.459 | 1.962 |

[Immediate KCP](delivery/immediate-results.txt) retains congestion control
and calls update and flush after every accepted datagram. Earlier updates
could batch acknowledgments over 10 ms. KCP 0.6.0 grows its congestion
window once per input that advances the unacknowledged frontier. Earlier
flushing changes both ACK grouping and data scheduling. The clean short
remote transfer grew from 544 to 972 datagrams. The change cleared all
clean playback trials but missed deadlines on all three lossy transfers.

[Embedded TCP](delivery/src/embedded.rs) uses smoltcp 0.14.0 with one
IPv4 TCP socket per side, Nagle and delayed ACK disabled, and 131,200 bytes
each for transmit and receive per side. Every transfer filled the server
send queue. No OS interface, LAN route or public listener exists. The server
creates its synthetic TCP host only after the existing 64-byte envelope
passes authentication, durable session admission and replay checking. A
test checks that a bad tag, wrong epoch and oversized packet create no TCP
state, send nothing and leave the floor unchanged. The fixture still uses
synthetic keys, known record lengths and local knowledge of receiver progress.
It does not enforce the full production contract or establish router silence.

[Raw measurements](delivery/embedded-results.txt) show both TCP variants
met all clean deadlines. Reno stalled in two of three random-loss transfers
with gaps up to 1,042 ms. CUBIC stalled in one. Random drops differed.
A separate controlled run discarded the first server datagram over 1,000
bytes after confirmation on the clean 40 ms link. Reno sent 2,572 packets
and CUBIC 3,174 per transfer, compared with roughly 985 normally. All six
met the short playback test with 500 ms startup credit. That credit can
mask unsustainable rates. Trace sequence numbers and retransmission timers
before attributing the extra packets to any particular recovery mechanism.
Test sustained loss, independent endpoint scheduling and physical Android
power use next. Do not infer a winner from three runs.

## WireGuard comparison

[WireGuard](https://www.wireguard.com/) carries IP over UDP. Compare the
same useful application bytes over TCP through WireGuard on the same two
machines, RTT, bottleneck, loss and outer MTU. Measure setup separately,
then sustained throughput, CPU per useful byte, battery and delivery gaps.
The direct TCP control omitted the admission layer. No WireGuard throughput
was measured. The embedded lab adds user-space TCP processing, per-packet
authentication and per-record encryption. Its 131,200-byte outstanding
payload budget alone limits sustained throughput at 40 ms RTT to roughly
26 Mbit/s when send credit requires a round trip. A 1 Gbit/s path at that
RTT needs about 5 MB in flight. Review memory and flow control before
increasing limits. Never disable congestion control to chase throughput.

## Repeat

From the delivery directory with the earlier Linux prerequisites run

```sh
cargo test --locked --features smoltcp
python3 carriers.py --immediate
python3 carriers.py --embedded
python3 carriers.py --embedded --loss
```

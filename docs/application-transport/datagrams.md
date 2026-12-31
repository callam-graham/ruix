# Draft 0 UDP and restart experiment

Run `python3 network.py` in [providers](providers). The script builds the
RustCrypto test executable before entering a fresh Linux user and network
namespace. It needs unprivileged namespaces, Python 3, ip, tc and netem.
Only loopback is enabled. Two connected IPv4 UDP sockets use fixed peers.
The default Cargo suite skips this socket test. It runs the counter tests
and the in-memory window, timeout and response budget checks.

## Packet path

The [driver](providers/src/handshake/network.rs) carries all four flights,
two maximum-size encrypted records and both authenticated closes over UDP.
The driver knows each encoded length from the sender and processes one
message at a time. That shortcut lets us test the draft envelope without
adding a fragment header or selecting a reliable carrier. It cannot decode
arbitrary independent streams. Both peers share a process and the driver
sets up a single synthetic grant, session and source pair before receiving.
There is no listener for arbitrary clients.

Each direction has its own derived envelope key, packet counter and
64-slot replay window. The driver splits at 1,126 payload bytes. At most
15 fragments fit one operation. It rejects datagrams above 1,200 bytes
using a 1,201-byte receive buffer. The receiver checks binding, expected
number and length, current grant, HMAC and freshness before copying a
fragment. The fixed batch keeps no unauthenticated payloads. Each batch
has a 300 ms deadline and at most 64 receives. Timeout aborts the run.
Reassembly accepts reordered fragments within that batch only. M1 goes
through the original admission check again after reassembly.

The server commits the session floor before constructing its peer. Each
fresh authenticated client datagram earns its UDP payload length in reply
credit. Every server send spends that credit until both Finished messages
succeed. The duplicate in the reordered run earns no credit. The test
checks the remaining 96 bytes after the exchange. Real peer discovery,
address validation, retry and ACK accounting, congestion control, multiple
grants and continuous revocation remain open.

## Persistent counters

The [counter](providers/src/handshake/counter.rs) uses a locked private
directory per role for this single grant and generation. Provisioning is
explicit. Opening never initializes missing files. The client reserves an
increasing value before transmission. The server accepts only a strict
increase. Writes use an exclusive temporary file, file sync, rename and
directory sync. The driver reopens both stores after session 1 and runs
session 2. The stale-session case precommits 2 on the server.

A separate witness file advances first. Inconsistent, missing, truncated
or oversized state blocks use. Tests inject errors after witness commit,
partial local write, file sync and rename. After reopening, disagreement
blocks further use or the new floor is already consumed. Tests also cover
a second owner, exhaustion and restoring an old local floor.

Both directories live on the same temporary filesystem. A snapshot that
restores both to a matching old value is undetectable here. The witness
models an independently protected authority. Production needs that
authority, grant and generation binding, separate device storage tests
and real crash and power-loss testing. No credentials are persisted.

## Local observation

The [capture](providers/network.py) uses AF_PACKET on loopback and checks
packet counts, reply bytes and unexpected IPv4 protocols including ICMP.
Altered, oversized, incomplete, stale-session and revoked openings each
produced zero server packets. This observation is limited to this IPv4
namespace and the capture interval. Router firewall behavior, IPv6,
timing leakage and Internet visibility remain untested.

One clean run took 494 microseconds from client reservation through the
last Finished, including socket setup and local storage. A run with 10 ms
netem delay per direction took 40.9 ms. Each delivered 16 KiB per direction
and authenticated both closes. Reversing batches and duplicating an opening
fragment also succeeded. Suppressing one encrypted data fragment after
the handshake timed out with zero bytes delivered. No retransmission was
attempted. These are individual functional observations and provide no
throughput estimate. The independent vector and existing Verus proofs
do not cover the new socket driver or filesystem implementation.

## Reliable delivery after confirmation

Run `python3 reliable.py` in providers on the same Linux host with hybrid
OpenSSL available for the existing delivery build. The [runner](providers/reliable.py)
starts in a new loopback namespace, performs the draft exchange over UDP
and then hands only sealed records to the [delivery process](delivery/src/compare.rs).
The separate Cargo workspaces keep their existing dependencies. The process
uses the delivery lab's synthetic KCP or [embedded TCP](delivery/src/embedded.rs)
envelopes and credentials. The initial draft opening, reply budget and
counter authority do not extend across this process boundary. There is no
second TLS session. These measurements test reliable delivery of encrypted
records after confirmation. They cannot establish silent admission for a
carrier or recovery of a lost handshake.

The client first sends one sealed byte. The server then supplies eight
batches of eight 16 KiB records. Only ciphertext from the carrier receiver
returns to the draft peer. Each record must authenticate in sequence and
match the expected plaintext. Both authenticated closes must verify.
Timing covers 1 MiB downstream including sealing, pipes, delivery, opening
and checking the data. It excludes setup, the one-byte request and closes.
Only one batch is outstanding. A slow pipe or batch barrier affects both
results. The test measures neither continuous streaming nor peak bandwidth.

[Local measurements](providers/reliable-results.txt) are medians of three
runs per setting, with 20 Mbit/s shaping, 20 ms one-way delay, loopback MTU
1280 and seeds 41 through 43. The loss case discards one downstream data
packet at the receiving carrier. The reorder case uses netem 2% reordering
without that forced loss. Seeds do not guarantee identical packet schedules.

| Path | Adaptive smoltcp Reno, MiB/s | Paced KCP, MiB/s |
| --- | ---: | ---: |
| Delay only | 1.141 | 0.221 |
| One dropped packet | 0.369 | 0.207 |
| Reordering | 0.339 | 0.236 |

All 18 runs verified the full stream. Keep adaptive Reno as the lead
experiment. Its performance also dropped substantially under impairment.
Compare continuous playback, queueing delays and memory use before making
a dependency decision. See the [verification scope](../../crates/connect/verification/README.md#datagram-and-persistence-decisions)
and [device recovery requirements](rollback.md).

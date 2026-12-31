# Streaming, recovery and ownership

Keep the experiment separate from deployed services. The next performance
comparison should change the reliable transport or its scheduling while
holding the handshake fixed. Deeper queues alone did little for these paths.

## Streaming

The [runner](delivery/stream.py) uses Linux network namespaces, connected
IPv4 loopback UDP sockets, 1,280-byte MTU, 1,200-byte payload cap and
netem. Each process runs one encrypted connection with both endpoints on
one thread. Parallel processes share the shaped loopback link. This tests
competition for bandwidth, not multiplexing or fairness in a shared server.
The [driver](delivery/src/compare.rs) checks each decrypted 16 KiB record
and limits KCP's pending server data to 128 segments. It leaves congestion
control enabled and polls KCP with a 10 ms update interval.

[Raw observations](delivery/stream-results.txt) include 24 completed
512 KiB transfers, four completed 4 MiB transfers and two deliberate
revocations. Depth counts records submitted before waiting for delivery.
Rates below are MiB/s of application data after confirmation.

| Path | Noise depth 1 | Noise depth 8 | TLS depth 1 | TLS depth 8 |
|---|---:|---:|---:|---:|
| 2 ms nominal RTT | 0.526 | 0.543 | 0.494 | 0.509 |
| 40 ms RTT, 20 Mbit/s | 0.182 | 0.154 | 0.187 | 0.156 |
| 40 ms RTT, 8 Mbit/s, 0.5% random loss per traversal | 0.161 | 0.126 | 0.198 | 0.085 |
| 4 MiB each, one TLS and one Noise process together, 40 ms RTT, 20 Mbit/s | 0.384 | 0.363 | 0.383 | 0.340 |

The first three rows are single connections. Each cell represents one
transfer. Random loss differs between runs. The longer paired test reached
roughly 6.4 Mbit/s combined at depth one and 5.9 Mbit/s at depth eight.
No claim about peak KCP speed, WAN performance or mobile battery use follows
from this workload. The driver counts the client receive progress locally
when enforcing depth. A real remote sender needs transport backpressure.
Test a paced, window-tuned KCP driver and a second mature carrier before
committing Selah to a transport. Use actual target bitrates and measure
buffer underruns, tail latency and queue memory.

## Security boundaries

The [policy proof](delivery/verification/policy.rs) checks five obligations
over [the state and queue functions](delivery/src/policy.rs) and
[the binding predicates](delivery/src/binding.rs). Admission precedes
confirmation. A fresh connection cannot skip to confirmed. Revocation
is terminal, even if later callbacks report success. An application enqueue
requires confirmation and a positive reservation within 128 segments.
The arithmetic cannot overflow. Binding checks require a current active
grant, matching generation and session, and a fresh authenticated packet.
The startup check rejects any discrepancy in counter, generation or status.

In each active revocation trial the receiver verified one record with more
data queued. The driver marked the connection terminal, persisted revocation,
discarded both KCP instances and cleared pending output. Its emitted packet
count stayed fixed over 30 further polls spanning about 300 ms. These checks
do not recall in-flight data or prove socket silence. The proofs assume
truthful inputs. They exclude crypto, OS I/O, schedulers, KCP internals,
and total memory or resource limits across connections.

## Recovery and ruix rollback

Use persistent service data such as `/var/lib/ruix-connect` outside the
store and generation directories, following the writable-directory pattern
in [Selah's service](../../scheme/lib/services/selah.scm). Keep keys out of
the store. Switch software generations without copying back mutable state.
The [test](delivery/tests/rollback.rs) switches a simulated current-system
symlink twice and confirms replay rejection. No running ruix system,
activation scripts, VM or physical storage device were modified.

[Anchored](delivery/src/lib.rs) exercises one offline grant and an exclusive
advisory directory lock. A separately retained trusted record is authoritative.
It is updated before the local copy and before delivering a new session to
the caller. Missing, damaged or mismatched state blocks startup. A partial
write leaves the running gate closed. Tests cover competing owners, rolling
back an accepted session or revocation, partial writes and a missing authority.
This storage exercise is separate from the throughput runs.

For a stale local backup, stop the service, keep the trusted record current,
revoke and advance the generation, replace both admission and handshake
keys in person, then restart. The test models generation advancement and
substitution of synthetic keys. It does not distribute keys. If the authority
is lost or its freshness is uncertain, invalidate old credentials and
re-enroll from trusted policy. Never rebuild the authority from that backup.
Two directories model separate recovery domains. They do not protect
against both being rolled back together. A real installation needs an
independently retained authority or an explicit offline recovery procedure.

## Dependency ownership

The weekly [workflow](../../.github/workflows/cve.yml) now checks each
transport workspace lockfile independently. A local ruix OSV check reported
zero findings for delivery (71 packages), lab (48) and streams (107).
Counts overlap. The [RustSec database](https://rustsec.org/) covers reported
advisories. These counts say nothing about audit effort or undiscovered
defects. Local code also needs its own review and regression process.

[The dependency projection](delivery/dependencies.py) counts distinct
normal and build package versions on the current Linux target. Replacing
Clatter while retaining its enabled crypto primitives, randomness and
zeroization dependencies, KCP and outer authentication projects 50 packages
to 44 before adding any replacements. The six removed are Clatter, arrayvec,
displaydoc, syn 1.x, thiserror-no-std and its derive crate. This says little
about code size or trust by itself.

Prefer owning a small, fixed state machine and keeping established primitive
implementations. Keep Clatter as a separate interoperability fixture. A
decision to own handshake composition should require a frozen specification,
independent vectors for both roles, negative and lifecycle tests, verifier
coverage of state and lengths, independent review and named responsibility
for fixes. Vendoring alone transfers patch tracking to ruix. The current
proofs establish no cryptographic assurance for a replacement.

## Repeat

From `docs/application-transport/delivery` with the prerequisites in
[the comparison](comparison.md), run

```sh
cargo test --locked
verus verification/policy.rs
verus verification/replay.rs
python3 stream.py
python3 dependencies.py
```

# Draft 1 sessions on the Ruix UDP carrier

Ruix owns the handshake composition and reliable delivery code. The
[hybrid handshake](../../crates/connect/FIXED-DRAFT-1.md) uses existing
cryptographic providers. It has no standard Noise pattern or Noise wire
compatibility. The [ordered stream](providers/src/handshake/network/owned.rs)
uses sequence numbers, selective acknowledgements and retransmission over
UDP. It has no TCP headers, virtual IP interface or embedded TCP stack.
smoltcp remains an optional comparison target.

## Experiment

Run `python3 session.py` in [providers](providers) on Linux with unprivileged
network namespaces, ip and tc netem. The driver builds the Rust test
profile without smoltcp. Each test process drives a connected pair of
loopback UDP sockets. Two simultaneous processes share the same queue
in the contention case. Each uses its own synthetic installation secret
and temporary file ledger. No enrollment or public service exists.

* The [session driver](providers/src/handshake/network/owned/session.rs)
  receives the two opening packets in order. Both tags and a durable
  insertion are required before directional state or a server response.
  The first two client packet numbers are reserved. Until both peers
  finish, the server spends authenticated input credit on every outgoing
  packet. A suppressed first response leads to a 200 ms receive timeout.
  The test makes one new attempt with fresh sockets, session ID and
  ephemeral material under the same credential. The first ID stays spent.
* After confirmation a type 3 control carries the encrypted request or
  close. Type 4 acknowledges its SHA-256 digest under the reverse envelope
  MAC. A timeout permits two retries of identical ciphertext with fresh
  outer numbers. A matching duplicate earns another receipt without
  reopening the record. Only one control is outstanding in this fixture.
* Type 1 carries a u64 chunk number and up to 1,093 ciphertext bytes.
  Type 2 carries a u64 cumulative ACK and u64 selective bitmap. All
  integers are big endian. Each direction retains the draft's 64-packet
  envelope replay window independently of reliable chunk numbering.
  The receiver checks each complete record before counting delivered bytes.
* The paced variant starts with eight chunks and grows by one per advancing
  ACK up to 64. New sends use smoothed RTT divided by window, with a
  100 microsecond minimum interval and a 20 ms initial RTT estimate.
  If smoothed RTT exceeds 130% of its lowest observation, suspend growth
  and reduce the window to seven eighths at most once per smoothed RTT.
  Loss still halves the window. The unpaced control starts at 64, so
  this comparison changes startup and congestion response as well as pacing.
* After eight verified records the cancellation trial sends a type 5
  encrypted cancel request. On receipt the server stops sealing new
  records and drains those already sealed. Both peers then close.
  The trial does not inject loss into the cancel request itself.

## Limits

One process still knows flight boundaries, expected record sizes and the
test schedule. The harness does not model independently scheduled peers,
delayed duplicates across phases, arbitrary handshake loss, a stalled
reader or sustained competition with TCP. The ledger witness remains
simulated. Verus checks shared window, pacing and congestion decisions,
replay predicates and credit arithmetic. It does not establish fairness,
timer correctness, handshake security or end-to-end reliability.

## Recorded run

The [raw results](providers/session-results.txt) cover three trials per
case at 20 Mbit/s, 10 ms delay each way and MTU 1,280. Of 30 process
runs, three rejected altered openings before server state and three
cancelled early. The other 24 verified 1 MiB each. Each rate measures
from request completion to the final verified record. Gaps include the
wait for the first record. Setup and close time are excluded from rates.

| Case | Median MiB/s | Median worst gap |
| --- | ---: | ---: |
| Unpaced | 1.540 | 18 ms |
| Paced | 1.664 | 43 ms |
| Paced with four consecutive large packets dropped | 1.135 | 188 ms |

The paced configuration gained 8% clean throughput with a longer initial
wait. Each burst took four retransmissions. Competing process rates
ranged from 0.863 to 1.051 MiB/s. Each process times its own transfer,
so adding these rates would not measure simultaneous aggregate throughput.
Median setup took 62 ms on the paced clean path and 290 ms with the
first reply suppressed. Each cancellation drained through record 11.
Losing the server close or its receipt required one retry in every trial.

Next separate the peers and test delayed and lost control messages,
including cancellation. Measure longer streams with changing capacity
and an independent TCP competitor before selecting any pacing policy.

The [independent peer follow-up](peers.md) separates the two endpoints,
exercises delayed and lost controls and measures contention with kernel TCP.

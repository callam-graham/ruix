# Draft 1 review evidence

Use the [review brief](crypto-review.md) for the scope, wire mapping,
reproduction commands and remaining assumptions. This supersedes the
grant and restart observations from the [first review](peer-review.md)
for the independent peer harness.

## Grant lifetime and restart

The server holds one [owner](providers/src/handshake/freshness/persistent.rs)
from admission until socket teardown. Local administrative events serialize
with session work. The owner becomes unusable before a durable update and
returns to service only after both writes succeed. A failed revocation
leaves the live owner disabled. Opening checks both directory locks, pending
files, exact digest, encoding and bounds. Lock guards release explicitly
during normal teardown, including when unrelated tests start a child process.

* The fresh-process test exits with code 73 immediately after authenticated
  admission, before any reply. A new process rejects the same pair. Restoring
  stale session data fails to open. Restoring the snapshot matching the
  retained witness permits opening and still rejects the replay. Revocation
  persists across another process and rejects a fresh ID. Reinstating the
  pre-revocation snapshot fails against the new witness.
* Pending-file tests force unsuccessful updates on both storage paths.
  These simulate I/O uncertainty. They do not simulate power loss. If a
  revocation never reached durable storage the operator must reconcile that
  intent independently before restarting.
* [Revocation trials](providers/revoke.py) inject a local event after
  admission, before encapsulation, before a handshake send, after client
  Finished, before traffic derivation, before request dispatch, before its
  receipt, before record sealing, before queued data, before retransmission,
  before close, before the final receipt and during linger. All 13 reached
  the named point and returned an error through the server teardown path.
  The first three observed zero server packets issued. The script checks
  internal counters and process outcomes. It does not capture kernel traffic.
* [Independent peers](providers/peers.py) also send an invalid-tag copy
  before each of the four post-opening handshake datagrams. The valid
  copies still complete the exchange and stream. Rejected envelopes do
  not extend the flight deadline. A failed contiguous record callback now
  stops release of buffered chunks and prevents sending that ACK.

## Independent bytes

The [reference generator](providers/examples/reference.rs) uses deterministic
public fixtures. Compare the [Draft 1 record vector](providers/draft1.txt)
with the [48-datagram trace](providers/wire1.txt). Each trace line is
`c_number` or `s_number` followed by a space and the complete UDP payload
in hex. The session ID is 32 copies of 0x09 for this trace and 0x08 for the
record vector. The remaining inputs are repeated byte values 1 through 7
for installation secret, ML-KEM seed, client X25519 scalar, client random,
encapsulation coins, server X25519 scalar and server random, respectively.
Use only public test material with the generator.

The trace begins with all six handshake datagrams. The client requests
`stream`, then receives one 16 KiB zero record, acknowledging each chunk.
It sends `cancel`. Both sides exchange closes. The first final receipt is
lost after issuance. The retry and replacement receipt each advance the
outer number without consuming a new record sequence. This deliberately
short trace exercises control encoding independently of the benchmark's
eight-record cancellation trigger.

## Transport timing

The [eight trials](providers/multi-results.txt) run one 24 MiB transfer
alongside two Linux TCP streams. Each TCP flow starts at the 1 MiB mark
and runs for ten seconds. Each direction has a 20 Mbit/s queue, limit 40,
10 ms delay and 0.5 ms jitter. Half the trials add 0.2% random loss.
Forward seeds are 17 and 41, reverse seeds 18 and 42. Compare bounded
selective repair immediately upon three later receipts with the same
policy requiring a minimum chunk age of 110% of smoothed RTT. Expired
head timers take priority. The age is time since send. It is independent
of the instant at which the first gap was observed.

| Age floor | Ruix MiB/s | TCP 1 MiB/s | TCP 2 MiB/s | Jain | Retries |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | 0.786 | 0.630 | 0.689 | 0.986 | 155.75 |
| 110% | 0.748 | 0.613 | 0.728 | 0.982 | 155.75 |

Rates and the three-flow Jain index are arithmetic means over four overlap
intervals per mode. Retries cover whole transfers. The added wait gave no
consistent advantage. Leave the default unchanged. Scheduling varies and
these results cannot predict mobile links. This matrix used the timing
build before subsequent owner and framing changes. Re-run with
`python3 congestion.py --multi` for a new sample.

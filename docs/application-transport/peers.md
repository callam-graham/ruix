# Independent Draft 1 peers

Run `python3 peers.py` in [providers](providers) with Linux user and
network namespaces, ip and tc. The [driver](providers/peers.py) builds
the isolated Rust provider tests without smoltcp. One test process binds
each end of a connected loopback UDP pair. The parent sends the same
fresh synthetic installation secret to each over private stdin pipes.
It observes progress for scheduling and measurement. No session keys,
flight bytes, ACK state or record buffers are shared by the processes.

The [peer code](providers/src/handshake/network/owned/peers.rs) uses the
existing Draft 1 context, admission, hybrid providers, transcript,
Finished checks and record channels. Only the server owns the temporary
ledger. Both endpoints generate their own ephemeral material. Setup
expects whole flights in order and aborts on loss. The earlier
[session experiment](session.md) covers restart with a new opening.
The replay witness still shares storage with the ledger.

## Controls

* Retain the original encrypted control and use a fresh envelope on each
  retry. Stop at four attempts or five seconds. An authenticated receipt
  identifies the original control by digest. Data can also confirm the
  request. Receiving the server close supersedes a pending cancellation.
* Remember one digest per received command. Reissue the receipt on an
  exact match. Reject a changed command in an occupied slot. A delayed
  duplicate stream request is sent after eight records in the delayed case.
* On cancellation finish already sealed records and drain outstanding ACKs.
  The server sends its close only after draining. The client answers with
  its own close. The server retains duplicate handling for 1.1 seconds
  after accepting that close so a lost final receipt can be recovered.
  Both endpoints check that record keys have been retired.
* Controls retry at 250 ms except cancellation, which waits 60, 120 and
  240 ms before its three retries. In an initial run with the longer
  interval, losing the first cancellation at record eight allowed the
  stream to reach record 40. The shorter initial wait is a lab choice.
  Long RTT paths need further testing.

Run `verus crates/connect/verification/ordered.rs` from the root.
The shared decisions and composition checks cover duplicate handling and
monotone retry exhaustion. The proof assumes the caller supplies accurate
state, equality checks and clocks. It excludes the handshake, network,
progress, storage durability and congestion response as a whole.

## Measurements

The loopback queue uses MTU 1,280, netem delay 10 ms, limit 160 and
20 Mbit/s shared across both directions. The steady and changing cases
verify 512 encrypted 16 KiB records each. The driver changes the rate to
8 Mbit/s at 2 MiB and restores 20 Mbit/s at 4 MiB. The timestamps include
the request and first-record wait and exclude handshake and teardown.
The reported gap is the largest interval between verified records,
including the initial wait. Each case is a single observation.

For contention the driver starts a backlogged Linux TCP sender after
1 MiB. It samples completed records and TCP bytes received over the same
five seconds, then stops feeding TCP. Queued TCP bytes may drain afterward.
The two TCP cases compare the original delay response with a diagnostic
variant that stops delay-driven reductions at 16 chunks. Loss can still
halve the window below 16. The last columns report the minimum window
and maximum smoothed RTT observed at delay reduction decisions.

## Results and unresolved starvation

[Recorded fixed-duration run](providers/peer-results.txt). All eleven
cases completed, including six single control drops and the late duplicate.
The lost cancellation stopped at 18 records after the retry adjustment.
The delayed request and repeated final close triggered duplicate receipts.
Steady delivery reached 1.781 MiB/s. The changing-rate phases measured
1.723, 0.737 and 1.796 MiB/s respectively.

| Five seconds of competition | Ruix MiB/s | TCP MiB/s | Worst Ruix gap over full transfer |
| --- | ---: | ---: | ---: |
| Current delay response | 0.078 | 1.991 | 2,129 ms |
| Diagnostic reduction floor | 0.188 | 1.952 | 193 ms |

A separate longer test starts TCP at 1 MiB and waits for Ruix to reach
7 MiB before stopping TCP. The original controller failed to complete
within the 90-second session budget. Use
`PEERS_CONTINUOUS=1 python3 peers.py` to repeat this stress case.
A timeout returns a failing test. The five-second measurements above
show recovery with the competitor removed. They do not resolve the
sustained failure.

With the current delay response, the window reached one chunk while
TCP held the queue. The 16-chunk experiment still ceded most capacity
to TCP. A hard minimum also risks excessive queues on smaller links.
Keep it experimental. Next compare a controller that can probe for
capacity after persistent queueing, using separate forward and reverse
bottlenecks and multiple RTTs. No production transport decision follows.

The [adaptive follow-up](congestion.md) repeats sustained contention
and compares independent forward and reverse queues. The default
`peers.py` controller retains the original behavior for comparison.

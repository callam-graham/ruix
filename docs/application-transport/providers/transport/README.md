# ruix-transport

Experimental Rust library for a single ordered stream direction. It is a
member of the isolated provider workspace and has no external dependencies.
Only the research harness uses it. No deployment before Ruix 1.0.

Run `cargo test --locked -p ruix-transport` in the parent directory. The
library operates on authenticated input supplied by its caller. It has
no listener, crypto, grant lookup or wire negotiation. It does not implement
TCP. The caller must bind each direction to one confirmed session and
discard all state on error, revocation or expiry.

* Create a `Sender` with an initial window and cap in 1 through 64.
  Call `can_send` and encode `next()` into the immutable frame. Call
  `enqueue` and immediately transmit the returned slice in a fresh
  authenticated envelope. One frame may contain up to 1,126 bytes.
* Pass verified sequence numbers and payloads to `Receiver::data`. The
  callback consumes contiguous bytes immediately. Supply downstream
  capacity or stop polling first. Payloads have a 1,117-byte ceiling.
  Draft 1 further limits the payload to 1,093 bytes. Send the resulting
  bitmap with the updated receiver base even after a duplicate.
* Feed the authenticated cumulative base and bitmap to `Sender::ack`.
  Bit zero is reserved. The sender retains at most 64 frames and records
  positive selective receipts until cumulative progress releases them.
  `rtt()` returns seconds. The caller owns pacing and window policy.
* Poll `retry` with the same recovery mode for the entire direction.
  Each call returns at most one borrowed retry. Reuse its exact bytes
  inside a new envelope with a fresh packet number. Never repeat record
  encryption. Treat retry exhaustion as terminal. Queue exhaustion at
  the sequence ceiling requires a fresh session.
* `policy` contains the lower-level functions shared with Verus. Use the
  preconditions in [policy.rs](src/policy.rs) when calling them directly.

The [experiment](../../burst-recovery.md) describes the comparison modes,
timing assumptions, proof boundaries and remaining work.

The [lifecycle module](src/lifecycle.rs) owns the control retry budget and
producer shutdown timer. Supply monotonic times to `Retries::poll`. On
`Send`, transmit the stored control inside a fresh envelope. Drop the timer
on confirmation. Poll `Shutdown` with the drain condition only after
the request was accepted and all sealed bytes acknowledged. Issue one
close on `Close`, poll its retry budget on `Retry`, and stop sending
stream data throughout shutdown. Check `accepts_final` before processing a
final close and call `confirmed` on the first valid one. During linger
only acknowledge matching duplicates. Discard state on retirement or
abort. See the [integration review](../../peer-review.md).

Use `Receiver::try_data` for fallible record processing. On callback
failure discard the session without sending a receipt. The optional
`Sender::retry_after` age floor applies to fast repair only. The head
timeout still takes precedence. See the [timing results](../../review-evidence.md).

Each receive slot stores its absolute sequence number with the bytes.
Only the exact next sequence can be delivered. A selective acknowledgement
requires a matching buffered sequence within the remaining window.
The receiver advances its base only after successful delivery. Continue
to discard the session on callback failure.

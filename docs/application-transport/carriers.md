# Reliable delivery with a fixed handshake

**Keep the public transport undecided.** Changing KCP settings did little
for short transfers and reduced throughput on the longer remote trial.
Linux TCP provides a useful performance target. A public TCP listener
responds during [connection establishment](https://www.rfc-editor.org/rfc/rfc9293.html#section-3.5)
before the application can check enrollment, so this control fails the
[silence requirement](../../crates/connect/SPEC.md).

## Results

[All 36 transfers](delivery/carrier-results.txt) completed and verified
every record. Cells give median application MiB/s over three trials, with
the worst observed gap between verified records in milliseconds in parentheses.
The first gap includes time from the start of streaming to the first record.

| Payload and shaped path | KCP | Paced KCP | Linux TCP |
|---|---:|---:|---:|
| 512 KiB, 2 ms RTT | 0.520 (91) | 0.507 (91) | 8.115 (44) |
| 512 KiB, 40 ms RTT, 20 Mbit/s | 0.158 (250) | 0.159 (270) | 1.193 (123) |
| 512 KiB, 40 ms RTT, 8 Mbit/s, 0.5% random loss | 0.136 (391) | 0.139 (362) | 0.614 (128) |
| 4 MiB, 40 ms RTT, 20 Mbit/s | 0.341 (250) | 0.246 (250) | 1.962 (123) |

Playback is a synthetic probe. Start 500 ms after confirmation and consume
one 16 KiB record every 32 ms (4.096 Mbit/s). A late record increments the
stall count and moves the next deadline to 32 ms after arrival. Consecutive
late records count separately. Both KCP variants missed deadlines on all
nine remote trials each. TCP missed none. All near trials met the deadlines.
These numbers do not predict underruns for a real Selah codec or player.

## Method and limits

Run `python3 carriers.py` from `docs/application-transport/delivery` on
Linux with Cargo, unprivileged user and network namespaces, iproute2 and
netem. The [runner](delivery/carriers.py) rotates order, resets shaping
per transfer and uses isolated IPv4 loopback at MTU 1280. Each process
runs both ends on one thread with synthetic credentials, the same
[hybrid Noise fixture](delivery/src/noise.rs), protected client confirmation,
16 KiB verified records and up to eight records outstanding. Time starts
after confirmation. The harness can observe both peers' progress locally.

* [Baseline](delivery/src/compare.rs) uses the prior 10 ms KCP update
  interval, congestion control, 128 queued data segment limit and 1,200-byte
  authenticated UDP envelopes. Both KCP variants reached 128 segments.
* Paced KCP sets both windows to 128, enables nodelay and fast resend at two
  indications, retains congestion control and schedules each direction at
  16 Mbit/s with 2 ms of burst credit. The separate pending output queue
  asserts a 256-datagram ceiling. These changes were tested together.
* [Linux TCP](delivery/src/tcp.rs) uses TCP_NODELAY and known record
  lengths. It has kernel buffering and no outer admission MAC, replay
  checks or KCP timers. Dashes in raw output mean unmeasured. The comparison
  cannot isolate the cost of one protocol or predict an authenticated UDP
  replacement. Random loss per traversal differs across runs. Loopback
  offload, scheduling and shared shaping differ from a phone on a WAN.

Next compare an ordered, congestion-controlled stream over the same
authenticated datagram interface. Hold the size cap, confirmation, replay
checks and pacing measurements constant. Instrument queue bytes, loss
recovery and time blocked by the send window. Repeat with actual media
bitrates and physical Android hardware before choosing a carrier. Keep
TCP as a private control. No public enrollment or fallback.

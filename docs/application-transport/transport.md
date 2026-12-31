# Retries, revocation and reliable delivery

## What ruix should own

Clatter is replaceable. It supplies the PQINpsk1 handshake and record
protection in one research fixture. Nothing in the user-to-installation
policy requires that pattern. The current Rust example does use concrete
Clatter key and channel types, so switching would require adapter work and
potentially re-enrollment. Keep the offline grant registry, revocation,
backend routing, bounded queues, cancellation and application APIs in
ruix. Let the selected transport library own its handshake, key schedule,
record protection and retransmission rules. In particular, Clatter cannot
simply be inserted into [QUIC's TLS integration](https://www.rfc-editor.org/rfc/rfc9001.html).

Writing our own library around established transports is reasonable.
Reimplementing Noise would add responsibility for protocol conformance,
test vectors, state transitions, erasure, malformed input and independent
review. Designing a new exchange would also need evidence for the protocol
itself. Neither step resolves the silent first-packet requirement by itself.
[Clatter](https://github.com/jmlepisto/clatter) reports no formal audit.
These experiments do not qualify it for protecting Epistle.

## Loss and concurrent policy changes

The [local harness](lifecycle.md) now separates starting a handshake from
confirming it. The test limits are eight pending exchanges, five seconds
per pending exchange and sixteen streams. They are experimental choices.
Pending capacity is global, so a busy installation could crowd out others.
Expiry is checked on use and cleaned up at the next opening. There is no
background erasure timer. The limits cover post-assembly entries only.

An exact repeat for the same current grant while pending returns the
same saved reply without extending the deadline or allocating another
slot. One confirmation opens one backend. An expired handle or a second
confirmation cannot open another. Repeating the opening after expiry
can still produce a fresh response. There is no durable replay suppression.
A lost reply and a copied first message can look identical. Distinguish
silence for a stranger from silence for someone with recorded traffic.

Thread barriers put revocation between opening and confirmation, and
between two writes. Both tests passed on Linux and Android. Reinstatement
did not revive the old pending handle. The reader drained bytes accepted
before revocation and saw EOF. A separate stalled-reader test filled a
nonblocking socket and confirmed the other stream still worked. Dropping
the stalled stream is a lab cutoff, not a production streaming policy.

A separate [DTLS control](lab/retry.py) used OpenSSL 4.1.1 with an external
test PSK, MLKEM768 and ChaCha20-Poly1305 on private Linux loopback. A
relay discarded one datagram, without interpreting or editing its bytes.
Time from client process start through receipt of the test response was
9 ms without loss, 1,014 ms without the first client datagram and 1,013 ms
without the first server datagram. Each case ran once. These observations
exercise [DTLS handshake recovery](https://www.rfc-editor.org/rfc/rfc9147.html#section-5.8),
not reliable delivery of application data or the Clatter retry fixture.

## Private stream controls

[Source](streams/src/main.rs) and [locked dependencies](streams/Cargo.lock).
A single-threaded Tokio runtime ran both ends on x86_64 Linux in a fresh
network namespace. The test used rustls with AWS-LC, TLS 1.3 and only
X25519MLKEM768, a temporary locally trusted server certificate, no client
authentication, no session resumption and no 0-RTT. TCP used TCP_NODELAY.
QUIC used Quinn and one bidirectional stream. No Clatter, application
gateway, HTTP or VPN was present. These listeners are private controls.

For each loss setting, 30 new connections per protocol alternated order.
The first timer includes connection establishment and a one-byte request
through receipt of the full 1 KiB response. The second measures another
request for 256 KiB on the same still-young connection. Every byte was
checked. Loopback MTU was 1,500, with 40 ms netem delay each way and
independent configured random loss. No bandwidth cap. Kernel segmentation
and aggregation mean this does not exactly reproduce wire packet loss.

| Loss | Transport | Cold 1 KiB median / p95 | Next 256 KiB median / p95 |
|---|---|---:|---:|
| 0% | TCP with TLS | 241.1 / 241.7 ms | 400.6 / 480.8 ms |
| 0% | QUIC | 161.3 / 161.7 ms | 444.2 / 446.7 ms |
| 1% | TCP with TLS | 241.2 / 1306.0 ms | 481.6 / 1641.5 ms |
| 1% | QUIC | 161.6 / 322.1 ms | 445.8 / 1001.6 ms |

[Clean run](streams/rtt80-loss0.csv) and [lossy run](streams/rtt80-loss1.csv).
Raw times are microseconds. The p95 is the 29th sorted observation of
30. Random loss was not paired or seeded, so tails are especially noisy.
QUIC saved about one RTT on cold opens. TCP had the lower clean median
for the second request. Keep QUIC as the first performance comparison for
interactive clients and TCP as a baseline. No decision on sustained media
throughput, fairness, multi-stream behavior or mobile energy follows.
Neither stock listener satisfies public silence. Do not expose either.

## Repeat

From this directory on Linux with unprivileged namespaces and netem:

```sh
unshare -Urn sh -ec 'ip link set lo up; python3 lab/retry.py'
cd streams
cargo build --locked --release
for loss in 0 1; do
    unshare -Urn sh run.sh "$loss%" "$PWD/target/release/stream-control" > "repeat-$loss.csv"
done
```

Run `python3 summarize.py` on the committed files. For a repeat, use
`python3 summarize.py repeat-0.csv repeat-1.csv`. The [lifecycle tests](lifecycle.md)
run separately. The stream controls and DTLS relay were not run on a phone.

# Second experiment — work before the first reply

## Result

Compare two published [Clatter 2.3.0 patterns](https://docs.rs/crate/clatter/2.3.0/source/src/handshakepattern.rs)
with identical ML-KEM-768, ChaChaPoly, SHA-512 and synthetic PSKs. The
[lab](lab/src/main.rs) tests library behavior in memory. No custom pattern
or internet listener is involved. Run `cargo run --release --locked` in
`lab`. Each release case uses 501 fresh handshakes with fixed installation
keys. Each PSK case presents the same first flight to a separate
mismatched and matching receiver, in that order. Debug builds run once.
Both directions of application data and the expected client public key are
checked. A public key match alone is not proof of possession.

| Pattern | First / reply bytes | Matching median / p95 µs | Wrong PSK median / p95 µs |
|---|---:|---:|---:|
| PQIK control | 3488 / 2208 | 61.04 / 65.43 | n/a |
| PQIKpsk1 | 3488 / 2208 | 67.01 / 70.56 | 67.32 / 70.91 |
| PQINpsk1 | 2400 / 2208 | 14.61 / 14.68 | 14.46 / 14.65 |

One Linux x86_64 release run on a Ryzen 5 5600X. Measures elapsed time for
the responder's first read only, excluding credential selection, session
construction, network handling, reassembly, response and teardown. The
mismatch cases represent complete library messages evaluated with the
wrong credential, not arbitrary network traffic. All 501 mismatches per
pattern returned errors before a write was requested. On an API 35 x86_64
emulator all three debug cases passed and sizes matched. ARM64 linked only.

## Why the cheaper result changes the question

PQIKpsk1 starts with a pinned responder KEM key. In the
[reader](https://docs.rs/crate/clatter/2.3.0/source/src/handshakestate/pq.rs)
the responder decapsulates before validating the PSK. PQINpsk1 omits the
responder static key and its initial KEM ciphertext. The first read has
no KEM decapsulation. The reply still uses ephemeral and static client
KEM keys. Server authentication now depends on the shared secret. Evaluate
identity linkability separately because the client static field precedes
the PSK token. Carry no application data in either first flight. Require
explicit evidence of client key possession before granting access.

The 1,088 byte reduction matters, but 2,400 bytes exactly fills two
1,200-byte payloads **without** any framing. Even one byte of extra
framing pushes it to at least three at that budget. Neither case fits one
ordinary datagram on a 1,500-byte MTU path.

## Resource and assurance decision

Both remain laboratory controls. A first read requires one complete buffer
and a selected PSK. Trying every grant makes the work proportional to
enrollment count. For example, 100 candidate reads at these wrong-key
medians represent about 6.73 ms or 1.45 ms of serial work per completed
message before other costs. These are projections, not load tests. Require
bounded lookup independent of family size, explicit aggregate byte, count
and lifetime limits before reassembly, and no per-source-IP trust. For
illustration, 256 pending payloads alone occupy 872 KiB or 600 KiB
respectively, excluding metadata, allocator and kernel buffers. A cap
bounds memory but cannot alone guarantee availability.

The [PQNoise paper](https://eprint.iacr.org/2022/539) is background.
[Upstream](https://github.com/jmlepisto/clatter) reports differences
including omitted SEEC and no formal audit. No independent assurance for
these exact PSK patterns, Rust implementation, Android storage and combined
deployment was established here. The lab cannot establish packet silence,
replay persistence, secure erasure, identity privacy or PQ forward secrecy.
Independent review remains a prerequisite for use with sensitive traffic.

## Reliable delivery

[Clatter's transport state](https://docs.rs/crate/clatter/2.3.0/source/src/transportstate.rs)
tracks directional nonces. It does not provide a peer registry, durable
first-flight replay policy, reliable streams or an automatic datagram
replay window. [KCP](https://github.com/skywind3000/kcp/blob/master/README.en.md)
illustrates a separate reliability engine with caller-supplied I/O and
time. Placing a reliability engine before authentication expands public
parsing and state. Placing it after authentication still requires secure
datagram ordering, duplication and loss semantics. [QUIC](https://www.rfc-editor.org/rfc/rfc9001.html)
integrates TLS with packet protection. It is not a drop-in reliability
library for Noise. Keep TCP and QUIC as private controls. No composition
has yet passed the first-reply requirement. Do not build a new UDP stack
on the strength of a microbenchmark.

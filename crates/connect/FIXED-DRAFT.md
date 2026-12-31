# Fixed hybrid exchange, review draft 0

This comparison candidate for the [security contract](SPEC.md) has a
[test-only event controller](src/draft/mod.rs). A [framing fixture](src/draft/wire.rs) reads and writes synthetic messages.
A separate [Rust-only test](../../docs/application-transport/handshake.md)
exercises the inner handshake, directional keys and encrypted application
records in memory. Its opening gate checks a fixed pair of authenticated
M1 packets before constructing the server peer. The [isolated UDP experiment](../../docs/application-transport/datagrams.md)
also exercises later messages and file-backed session counters with a
simulated witness. No production carrier or rollback authority is present.
It is a new composition without independent security analysis. Do not enable
it on a network. Keep [hybrid TLS](HYBRID.md) as the reference. No fallback
between profiles is permitted, including after timeout. Provision the chosen
profile offline. The two candidates must never share derived keys.

## Encoding and context

All integers are unsigned big endian. Concatenation is written ||. Quoted
strings are ASCII without terminators. H is SHA-256, MAC is full HMAC-SHA-256,
Extract and Expand are [HKDF-SHA-256](https://www.rfc-editor.org/rfc/rfc5869).
Use existing implementations of every primitive. LP(x) is u16 length in bytes
followed by x. No normalization on receipt. The administrator provisions one
canonical service identifier of 1 to 64 UTF-8 bytes without NUL.

```
D = "ruix-connect/fixed/draft0"
C = LP(D) || 0x02 || 0x01 || server_id[16] || grant_id[16]
    || generation:u64 || session:u64 || LP(service)
root_prk = Extract(H(C), installation_secret[32])
K(prk, label, context, length) = Expand(prk, LP(label) || context, length)
outer_c = K(root_prk, "client envelope", H(C), 32)
outer_s = K(root_prk, "server envelope", H(C), 32)
psk = K(root_prk, "handshake", H(C), 32)
```

Version 2, suite 1 designate only this draft. Context is reconstructed locally.
Server ID and service never appear as clear strings in the exchange. The
server derives the user from the active grant. Generation and session are
nonzero. Reuse the [envelope layout](SPEC.md#candidate-authenticated-datagram-fixture)
with version 2, directional keys above and 1,200-byte maximum. Packet numbers
start at 1. Keep the 64-number replay window and the durable session rules.
The existing version-1 code must reject these packets.

The outer gate accepts only a current grant and authenticated opening before
transport allocation. Reserve the session before first send and commit the
server floor before replying. Use a fixed peer tuple. Limit all replies,
including ACKs, to cumulative authenticated input bytes until a fresh
server challenge has returned. For the TCP carrier, require the client to
acknowledge a fresh unpredictable server sequence before lifting the limit.
If the carrier cannot demonstrate address validation, keep the cap until
client Finished. An authenticated packet alone is insufficient. The proposed
TCP proof and byte accounting require independent review.

## Ordered stream

Each message M is kind:u8 || length:u16 || body, with length counting only
body bytes. Reject a wrong kind or length before allocation. Read exactly
that many bytes from the reliable stream. TCP boundaries have no significance.
Never parse partial messages, accept extensions or repeat a flight. Retries
belong to the carrier. Hash complete encoded messages exactly once.

| Kind | Sender | Body | Bytes |
|---|---|---|---:|
| 1 | Client | fresh random[32] || ephemeral ML-KEM-768 encapsulation key[1184] || ephemeral X25519 public[32] | 1248 |
| 2 | Server | fresh random[32] || ML-KEM-768 ciphertext[1088] || ephemeral X25519 public[32] | 1152 |
| 3 | Client | client Finished tag | 32 |
| 4 | Server | server Finished tag | 32 |

Both shares span multiple outer packets. Generate all randomness independently
from the OS CSPRNG per session. Use [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)
key checks and encapsulation/decapsulation and [RFC 7748](https://www.rfc-editor.org/rfc/rfc7748#section-6.1)
X25519 with mandatory all-zero result rejection. Preserve provider implicit
rejection behavior. The client generates the KEM pair, the server encapsulates.
Use the [hybrid group ordering](https://datatracker.ietf.org/doc/html/draft-ietf-tls-ecdhe-mlkem-05#section-4).
This ordering alone gives no security proof for the composition.

```
T2 = H(C || M1 || M2)
hs = Extract(psk, kem_secret[32] || dh_secret[32])
M3.body = MAC(K(hs, "client finished", T2, 32), T2)
T3 = H(C || M1 || M2 || M3)
M4.body = MAC(K(hs, "server finished", T3, 32), T3)
T4 = H(C || M1 || M2 || M3 || M4)
client_key = K(hs, "client traffic", T4, 32)
server_key = K(hs, "server traffic", T4, 32)
client_iv = K(hs, "client iv", T4, 12)
server_iv = K(hs, "server iv", T4, 12)
```

Verify tags with provider constant-time equality. M2 alone never authenticates
the server to the application. The server must validate M3 before writing M4.
The client must validate M4 before accepting or sending records. The server
may dispatch only after successful M4 write. Recheck grant currency at every
transition. Erase ephemeral private material and both shared secrets after
extraction, handshake material after traffic derivation, and session state on
failure or close. Keep long-term key storage separate. No secret logging.

## Records and limits proposed for review

Use [ChaCha20-Poly1305](https://www.rfc-editor.org/rfc/rfc8439#section-2.8)
with the directional key and nonce IV XOR (four zero bytes || sequence:u64).
Each direction begins at zero. Header = kind:u8 || plaintext_length:u16 ||
sequence:u64. AAD = T4 || direction:u8 || header (client 0, server 1).
Wire bytes = header || ciphertext || tag[16]. Accept only next sequence,
kind 5 for 1 to 16,384 bytes or kind 6 for authenticated empty close.
Advance once after successful seal or open. A partial write retains the
original sealed bytes. Never seal again with the same nonce. Close ends the
sending half. Require both closes for a clean session end. EOF, later data
on a closed half, or an incomplete operation is an error.

Provisional ceilings per direction are 2^20 records including close, 8 GiB
plaintext, eight queued records and 2^32 outer transmissions. Reserve the
last record for close. Initiate a fresh session before any limit or one hour.
Allow 10 seconds for admission and handshake together, 60 seconds idle and
five seconds for close. Abort on exhaustion or uncertain state. One session
per grant, at most 32 globally, 1 MiB of protocol buffers per local session,
and 64 received packets per scheduling turn. These are proposed lab bounds.
Total process memory, fair scheduling, CPU and retransmission budgets and
clock behavior under suspend still require measurement and enforcement.

Drop rejected outer frames silently without changing live state. On an
inner failure abort without a diagnostic response, clear queues and retire
the session. No early data, resumption, migration, in-band enrollment,
renegotiation, weaker mode or automatic retry of application operations.

## Test framing boundary

The synchronous fixture uses a caller-owned 16 KiB scratch buffer and
fixed headers. It reads one message at a time, checks kind and length
before the body, and checks incoming sequence numbers before ciphertext.
The record tag and handshake fields are opaque. The test driver supplies
a synthetic verdict in framing tests and a provider verdict for Finished
and encrypted records in the isolated experiment. Parsing alone never
confirms a peer. A failed read or write ends the session. The sender
checks the proposed transition before writing and commits after a full
write. A future asynchronous driver must retain partial bytes and recheck
grant currency and time at completion. No listener uses this fixture.

## Review before integration

Require independent review of PSK and hybrid composition, identity binding,
confirmation, forward secrecy after later PSK disclosure, erasure, amplification
and failure behavior. Require two implementations' vectors for every message,
transcript, derived key and record, using disposable inputs only. Include
wrong roles, reordered or truncated flights, context changes, invalid shares,
repeated nonces, close truncation and crash/restore tests. Continue extending Verus to
cover parser lengths, transcript event order, per-direction counters, close
and terminal transitions. See the [executable transition proofs](verification/README.md#executable-controller-transitions) for current scope.
Compare native dependencies, device memory and maintenance responsibility
against TLS before selecting either profile.

[Draft 1](FIXED-DRAFT-1.md) is a separate experiment with server-only
opening replay storage. It does not relax this profile's counter rules.

# Hybrid test profile 1

This is an executable reference for the [security contract](SPEC.md).
The [Rust harness](src/fixed/frame/profile.rs) runs both roles in memory
with synthetic credentials. The framing and controller are owned by ruix.
The existing private TLS provider handles the hybrid exchange, transcript,
Finished checks and record cipher. This profile is one candidate and has
no network entry point or interoperability commitment.

## Inputs and separation

Assume an offline random 32-byte grant root, preselected 16-byte server
and installation IDs, a matching canonical service of 1 to 64 UTF-8 bytes
without NUL, and an active, already reserved nonzero generation and session.
The fixture fixes the IDs and supplies synthetic grant currency. Never use
its constants to provision a device.

Use [HKDF-SHA-256](https://www.rfc-editor.org/rfc/rfc5869#section-2) with
ASCII salt `ruix-connect/test/hybrid-v1`, the root as input key material
and 32 output bytes per purpose. Encode info by concatenating these fields
with no padding or terminator, integers unsigned big endian.

| Field | Bytes |
|---|---:|
| Purpose | 1 |
| Server ID | 16 |
| Installation ID | 16 |
| Generation | 8 |
| Session | 8 |
| Service byte count | 1 |
| Service | As counted |

Purpose 1 authenticates client frames, 2 authenticates server frames and 3
is the external TLS PSK. The root never enters TLS. A change of scope alters
all three outputs. Independent Python HMAC vectors check the three outputs.
Use the [74-byte overhead envelope](SPEC.md#candidate-authenticated-datagram-fixture)
with separate send counters and receive windows. Verify before releasing
any bytes to the inner protocol. A rejected duplicate delivers nothing.

## Four controller events

1. ClientShare carries the TLS 1.3 ClientHello. The external PSK identity is
   the 64 lowercase hex digits of SHA-256 over the ASCII label
   `ruix-connect/private-tls/v2`, server ID, eight-byte big-endian generation,
   installation ID and exact service bytes, concatenated in that order.
   The outer HMAC provides no secrecy.
   A passive observer may learn this identity. The full ClientHello spans
   multiple frames. The server handshake starts only after verified delivery.
2. ServerShare carries ServerHello through server Finished. Require
   X25519MLKEM768 and TLS_CHACHA20_POLY1305_SHA256. The client verifies
   server Finished before accepting this event. The external PSK and fresh
   hybrid exchange are both required. No certificates, tickets, resumption,
   PSK-only mode, early data or retry flight in the fixture.
3. ClientFinish carries the TLS client Finished. Require the server provider
   to complete verification before it can issue confirmation.
4. ServerFinish is a separate protected TLS application record containing
   exactly the ASCII bytes `ruix-connect/confirmed/v1`. It acknowledges
   receipt of client Finished. The server advances after writing it, the
   client after verifying it. This is distinct from TLS server Finished
   in event 2. Neither role releases user data before its fourth event.

Use the [hybrid group encoding](https://datatracker.ietf.org/doc/html/draft-ietf-tls-ecdhe-mlkem-05#section-4)
with ML-KEM-768 followed by X25519 in each share and in the combined secret.
The client share is 1,216 bytes and server share 1,120 bytes. Follow
[TLS 1.3 section 7.1](https://www.rfc-editor.org/rfc/rfc8446#section-7.1)
including the external binder, transcript hashes and labels. Extract the
early secret from the purpose-3 PSK, mix the hybrid secret at the handshake
extract, then derive the master secret and independent application traffic
secrets. OpenSSL owns these operations, the record sequence and nonce rules.
The fixture checks provider selection and the client share length. It does
not independently inspect intermediate TLS secrets or prove the provider.

## Scope of the result

Run `cargo test --locked -p ruix-connect --features private-tls fixed::frame::profile`.
The positive exchange verifies a 16 KiB request and two-byte reply. Each
frame is replayed and rejected before a second delivery. The error cases
cover a bad outer tag, mismatched inner PSK, altered client finish with a
valid envelope, withdrawal of grant currency, incorrect protected server
acknowledgment and altered TLS application ciphertext with a valid envelope.
The harness aborts both local controllers on error. A real remote peer
would need its own deadline and policy checks.

The in-memory relay supplies ordered delivery and explicit flight boundaries.
It makes no claim about a network parser, smoltcp integration, persistent
session reservation, rate limits, anti-amplification, router silence, or
Android. The existing Verus checks cover individual decisions and assume
correct authentication inputs. Independent protocol review and negative
interoperability tests remain required before any deployment.

The [delivery lab](../../docs/application-transport/stress.md) separately
exercises this profile over synthetic TCP inside authenticated loopback UDP.
It shares the schedule, envelope and transition predicates. It uses its own
TLS driver and does not expose this adapter to a socket.

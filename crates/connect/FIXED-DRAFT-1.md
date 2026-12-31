# Fixed hybrid exchange, review draft 1

This experimental alternative to [draft 0](FIXED-DRAFT.md) moves durable
opening replay state to the server. Only the differences below apply.
Keep the symmetric installation credential, hybrid ephemeral exchange,
Finished checks, record format, limits and silent rejection rules. Provision
one profile offline with a dedicated secret. Never negotiate or fall back.
The [fixture](../../docs/application-transport/providers/src/handshake/second.rs)
operates in memory with synthetic credentials. No public listener.

## Context and authenticated datagrams

Use the same length prefixes, byte order, suite and key schedule with

```
D = "ruix-connect/fixed/draft1"
C = LP(D) || 0x03 || 0x01 || server_id[16] || grant_id[16]
    || generation:u64 || session_id[32] || LP(service)
header = 0x03 || direction:u8 || grant_id[16] || generation:u64
         || session_id[32] || packet_number:u64
packet = header || payload || MAC(outer_direction, header || payload)
```

Draw the session ID independently from the OS CSPRNG before each attempt.
Abort on entropy failure. The ID is public. Do not reuse the ephemeral
keys or rely on the server to detect broken client randomness. The client
needs no persistent session counter. Packet numbers still start at one per
direction and the 64-packet window applies within each session.

The 66-byte header and 32-byte tag leave 1,102 payload bytes. The opening
is exactly packets 1 and 2 from the client, carrying 1,102 and 149 bytes
of M1. Require the expected lengths, fixed context, same ID, both tags
and canonical M1 header. The fixture takes an ordered pair. A future
network adapter must bound partial state, authenticate before retaining a
fragment and bind the source tuple. Keep the draft 0 reply budget.

## Durable decision

For each active grant generation, serialize admission against an exact set
of consumed IDs with a provisioned hard limit. Reject duplicates, stale
bindings and exhaustion silently. Durably insert before server KEM work,
response or dispatch. A failed handshake still spends its ID. On uncertain
commit, send nothing and disable that owner pending reconciliation.
A lost reply requires a fresh attempt. Never evict by age or clear a live
generation on reboot. Revoke, terminate sessions and provision a fresh
grant ID, higher generation and new secret before resetting the set.

This trades a client counter for server writes and storage proportional to
attempts. A credential holder can exhaust its own quota. An unseen delayed
opening can still consume an entry. The server cannot infer recency from
a random ID. [The Linux experiment](../../docs/application-transport/rollback.md)
uses a simulated witness. Restoring both files together can restore old
admission state. A trusted recovery procedure or independent freshness
authority remains required.

## Checks

In `docs/application-transport/providers`, run
`cargo test --locked --release --features rust` and
`cargo run --locked --release --features aws,crux --example reference -- draft1 | cmp - draft1.txt`.
The independent generator uses the same public coins as draft 0 plus
32 bytes of 0x08 for the session ID. It covers the opening, transcript
outputs, both directional traffic keys and encrypted data and closes.
The restart test replays an opening against a reopened ledger and checks
that no server randomness is requested.

Run `verus crates/connect/verification/freshness.rs` from the root.
The executable eligibility predicate is shared with the file and memory
ledgers. The separate abstract set proofs assume retained entries and
model commit, revocation and generation changes. They do not verify the
I/O, cryptography, entropy, callback ordering or a running network service.

A separate [Linux session harness](../../docs/application-transport/session.md)
exercises this opening and subsequent authenticated datagrams in a private
loopback namespace. Its transport framing and timers remain experimental.

## Independent review target

The [review brief](../../docs/application-transport/crypto-review.md)
fixes the UDP mapping, specifies precedence over the older counter profile
and links the complete packet trace. Use the independent peer experiment
for the implementation review. No production provider is selected.

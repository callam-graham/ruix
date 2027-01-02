# Ruix Connect Draft 1 independent review brief

**Start with the [operating assumptions](../../crates/connect/README.md#operating-assumptions).**
The administrator meets each user with their device and privately distributes
a unique credential in person. Review begins after that handoff. The network,
including traffic from other enrolled users, remains untrusted.

**Decision sought.** Is the fixed exchange suitable for further implementation
under the assumptions below? Identify changes required before freezing a wire
version. Treat a recommendation to abandon the composition as a valid outcome.
The target is a test-only protocol for one native app stream. Deployment remains
deferred until at least Ruix 1.0 and requires a separate decision.

## Reading order and scope

1. The [security contract](../../crates/connect/SPEC.md) describes the trust
   boundaries. The [base exchange](../../crates/connect/FIXED-DRAFT.md) defines
   the four handshake messages, labels, key schedule and record layer.
2. [Draft 1](../../crates/connect/FIXED-DRAFT-1.md) takes precedence for
   version, context, header, opening and freshness. **Use version 3, suite 1,
   a fresh random 32-byte session ID and an exact server set.** Disregard the
   client counter and server floor in the older documents. All 32-byte strings
   are in the ID domain. There is no version negotiation, migration, resumption,
   early application data or fallback. No TCP address proof applies.
3. The UDP mapping below specifies the independent-process experiment.
   [Peer code](providers/src/handshake/network/owned/peers.rs) and the
   [trace](providers/wire1.txt) are the implementation and test evidence.
   Report any discrepancy with the written profile. Earlier simulations,
   private TLS, KCP and smoltcp are comparison material.
4. Scope includes the boundaries between the envelope, handshake, records,
   ordered delivery and revocation. The reviewed code lives in the isolated
   provider workspace and imports selected controller sources from
   [ruix-connect](../../crates/connect/README.md). The installed distribution
   has no Draft 1 listener. No claim of conformance to Noise or WireGuard.

## Parties, trust and questions

An administrator personally provisions a unique random 32-byte installation
secret per device, user and service, with server ID, grant ID, generation
and canonical service. Only the server maps the grant to a user and backend.
A device with a copied secret is indistinguishable from its source. Either
holder can impersonate either side for that grant. The gateway sees plaintext.
Application authorization, update signing, device storage and end-to-end chat
security are separate. Assume an active network, malicious enrolled clients,
restarts and loss of local storage. The selector, sizes, addresses and timing
are observable. Silence concerns protocol replies only.

Please report the assumptions and evidence for each requested property, along
with any changes needed to the specification, implementation or tests.

| Review question | Code and assumptions to examine |
| --- | --- |
| What authentication and transcript agreement does each role have at Finished and dispatch? | [Handshake](providers/src/handshake.rs), [opening](providers/src/handshake/second.rs), exact labels, context reconstruction and role checks. No early service call. |
| What confidentiality can be claimed for recorded traffic after later installation-secret disclosure? | Ephemeral ML-KEM-768 and X25519, extraction order, fresh entropy and erasure. Distinguish passive recording from active compromise during a session. [KEM adapters](providers/src/handshake/kem.rs) and [records](providers/src/handshake/records.rs). |
| Are the record and envelope boundaries appropriate for each kind of traffic? | Outer keys depend on the installation secret and public context. Only records use the hybrid traffic keys. ACKs and receipts have outer authentication only. Evaluate whether post-confirmation control needs a separate session binding before further development. |
| What assumptions support freshness, revocation and silent admission? | [Persistent owner](providers/src/handshake/freshness/persistent.rs), [replay predicate](../../crates/connect/src/fixed/window.rs), response budget and the real ordering of checks. Assume one serial owner, a current independent witness and a fixed tuple. |
| How is authority transferred between processes? | [Witness transactions](providers/src/handshake/freshness/authority.rs), [split lab peers](providers/src/handshake/freshness/authority/two_host/flights.rs) and [owner proof](../../crates/connect/verification/README.md#ownership-and-recovery). Check the binding between a connection and its owner, late replies, recovery from uncertain commits and the interval before a backend effect. |
| What may the application observe after interruption or retry? | [Ordered queues](providers/transport/src/lib.rs), [shutdown](providers/transport/src/lifecycle.rs), [shared transitions](../../crates/connect/src/draft/transition.rs). A chunk ACK is transport receipt only. No exactly-once application guarantee. |

## UDP mapping for the review

All numbers are unsigned big endian. Header and tag consume 98 of 1,200 bytes.
Each direction starts at packet 1. Count every attempted transmission, including
retries. The authenticated prefix binds version, direction, grant ID, generation
and session ID. Verify the directional MAC over the entire header and payload
before processing the payload. Require the expected flight length or role-specific
frame shape and enforce the 64-number replay window. Drop rejected envelopes.
A record authentication or state failure retires the session.

| Flight | Sender numbers | Payload bytes | Datagram bytes |
| --- | --- | --- | --- |
| M1 | client 1, 2 | 1102, 149 | 1200, 247 |
| M2 | server 1, 2 | 1102, 53 | 1200, 151 |
| M3 | client 3 | 35 | 133 |
| M4 | server 3 | 35 | 133 |

The server spends the opening ID durably before KEM work or a reply. M2
spends 1,351 of 1,447 received bytes. M3 adds 133 before M4 spends 133.
The fixture takes an ordered pair at opening. Subsequent flights have a
two-second wait within the ten-second setup limit. A lost flight requires
a new attempt, new ID and new ephemeral material. The independent peers use
connected loopback sockets. No public demultiplexer is present.

After confirmation, the first payload byte identifies the frame. The stream
sequence, record sequence and packet number are separate counters.

| Kind | Payload after kind | Semantics |
| --- | --- | --- |
| 1 | chunk index u64, 1 to 1093 ciphertext bytes | Server to client, starting at index zero. The lab splits each 16,411-byte sealed media record into 15 full chunks and 16 remaining bytes. |
| 2 | next missing index u64, bitmap u64 | Client to server. Bit i names base + i. Bit zero must be clear. Merge positive receipts only within the issued range. |
| 3 | encrypted request or close record | Client request is ASCII `stream`. Either side's close has an empty body. Inner kinds are 5 and 6 respectively. |
| 4 | SHA-256 of original kind and complete encrypted control | A receipt for request, cancellation or close. Excludes the outer header and tag. |
| 5 | encrypted data record containing ASCII `cancel` | Client cancellation after request. Drain pending sealed records. |

A retry preserves the exact inner bytes and gets a fresh outer number. Duplicate
controls receive another receipt by digest without reopening the record.
Contiguous data may confirm the request. A matching final close allows server
linger for 1.1 seconds, with no extension on duplicates. Record keys retire
on both closes. Envelope keys remain available during linger. Revocation or
uncertainty stops processing without sending a close. Bytes already sent
cannot be recalled. The lab uses a known record count and synthetic contents.
General application framing remains undecided.

## Evidence and limitations

* [First review](peer-review.md) and [follow-up](review-evidence.md) separate
  tested properties from assumptions. The independent generator uses AWS-LC
  and portable libcrux. The primary path uses RustCrypto and Dalek. Both
  generators were developed in this project. Agreement demonstrates byte
  compatibility only.
* The witness is a digest in a separate private directory on the same host.
  Restoring both directories together, loss of the authority, hostile local
  writes and recovery from an uncertain administrative decision require an
  operational design. Never reset an active generation to recover capacity.
* The lab uses one synthetic grant and a serialized event loop. Initial
  two-packet buffering, allocation before validation, OS-level silence,
  multi-client quotas, revocation notification delivery, clock behavior
  across suspend and physical secret erasure remain outside the evidence.
  The controller checks record deadlines at transitions. The socket harness
  also has a 90-second experiment cutoff. It does not prove continuous
  enforcement of every resource or idle limit.
* [Verus coverage](../../crates/connect/verification/README.md) concerns
  specified predicates and state transitions. Cryptographic composition,
  provider internals, file system durability and the full event loop remain
  outside those proofs.

## Reproduction

Use Linux, Rust with rustfmt and Clippy, Python 3, iproute2 with netem,
unprivileged user and network namespaces, a C toolchain and CMake for the
comparison provider, and the pinned Verus release in the verification notes.
Fetch locked dependencies once if necessary. Run from the extracted root.

```sh
sha256sum -c SHA256SUMS
cd docs/application-transport/providers
cargo fetch --locked
VERUS=/absolute/path/to/verus bash review.sh
```

The script runs library and provider tests, rebuilds three known answers,
checks all Connect Verus harnesses and runs isolated revocation and UDP
regressions. Ignored experiments for other carriers stay outside the gate.
For the optional timing study run `python3 congestion.py --multi`.
From the source checkout run `python3 snapshot.py` in providers to produce
the review subset. Verify its archive digest over a trusted channel.
The manifest detects changes within a copy and supplies no signature.

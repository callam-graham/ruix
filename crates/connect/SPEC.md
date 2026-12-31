# ruix-connect security contract v0.1

See the [TLS-independent comparison draft](FIXED-DRAFT.md) for a proposed wire profile.

Research requirements for one native app stream per connection. This version
fixes the behavior every candidate must implement. Wire encoding, transcript
construction, key schedule, crypto provider and reliability protocol remain
unselected. Do not ship either fixture. A wire profile needs a separate
versioned specification and independent review before implementation in
ruix-connect.

## Trust and scope

* A trusted administrator meets the user and device in person. Provision an
  opaque random 16-byte grant ID and independent random 32-byte secret per
  installation, user and service. Reject duplicate IDs. Bind the intended
  server, canonical service identifier and grant generation at provisioning.
  Only the server decides the user and backend. Never accept a destination,
  path to the LAN, account or permission asserted by a client.
* No network enrollment or recovery. Reinstall, device replacement, suspected
  copying and secret rotation require fresh provisioning and retirement of the
  old grant. Signed updates preserve private app data. Exclude secrets from
  APKs, logs, crash reports, backups and the store. Separate signing authority,
  grant administration and unprivileged packet processing.
* Assume hostile networks and enrolled clients, including spoofing, replay,
  loss, reordering and malicious resource use. A stolen PSK permits both
  client and server impersonation for its scope. A stolen database exposes
  all contained grants. Treat the gateway as trusted with plaintext. Services
  still enforce object permissions. Epistle needs separate end-to-end security
  if the gateway or service must be unable to read conversations.
* Observers can see addresses, sizes, timing and potentially a linkable grant
  selector. Silence cannot prevent link saturation or conceal a live session.

## State and failure contract

1. **Closed.** Accept at most 1,200 UDP payload bytes. Discard truncated,
   fragmented or noncanonical packets. Before authentication allow a bounded
   fixed header parse, one bounded local lookup and at most one symmetric tag
   verification covering the entire envelope including direction, version,
   selector, generation, session, packet number and payload. Never allocate
   per-peer state, write storage, start timers, parse transport frames, run a
   KEM, contact a service or emit a response on unauthenticated input.
   Include kernel reassembly and connection tracking in the router review.
2. **Admitted.** Require an active current grant and fresh authenticated
   opening. Reserve a nonzero increasing session counter durably on the client
   before sending and commit the server floor before any response. Serialize
   ownership per grant. One live session per grant in this profile. A new
   connection requires closing the previous one. Bind the peer address for
   its lifetime. No migration or implicit address authorization. Cap bytes
   sent at bytes received until proof of return reachability. A copied,
   previously unseen valid packet can race the original. Test that case
   separately from rejected duplicates.
3. **Handshaking.** Use separate directional admission keys and a distinct
   handshake PSK from a reviewed domain-separated derivation. Require mutual
   PSK authentication and fresh ephemeral X25519 plus ML-KEM-768 in every
   session. Bind roles, server, version, suite, service, ID, generation,
   session and all key shares to the authenticated transcript. Require
   explicit proof of possession of the resulting traffic secrets from each
   peer before releasing application data. No fallback, tickets, resumption,
   early data or PSK-only sessions. Discard ephemeral secrets on completion
   or failure. Require independent evidence that later PSK disclosure cannot
   recover recorded sessions after erasure. [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)
   defines the KEM only. It does not establish these protocol properties.
4. **Confirmed.** Recheck the grant before dispatch and at each enqueue.
   Use authenticated ordered records with independent directional keys and
   unique nonces. Limit plaintext to 16 KiB per record and eight outstanding
   records per direction. Backpressure before allocating. For the KCP trial
   reserve at most 128 pending data segments. Authenticate every datagram
   before transport processing. Per direction, accept a positive packet
   number once within a 64-packet sliding window, advancing only on success.
   Retransmit stored ciphertext under fresh outer packet numbers. Require
   authenticated end of stream. Unexpected EOF fails incomplete operations.
5. **Terminal.** Revocation, replacement, policy loss, authentication failure
   inside the admitted stream, deadline, exhaustion or storage uncertainty
   stops dispatch, writes, callbacks and retries. Drop queued output and
   erase secrets. Late events cannot reopen a terminal session. Invalid
   outer packets are silently discarded without disturbing a valid session.
   Already delivered bytes and external effects cannot be recalled.

Reject counter wrap. Rekey by a full new session before any suite usage
limit. Require explicit finite handshake and idle deadlines, session lifetime,
byte and record ceilings, aggregate and per-grant memory, CPU and retry budgets
in the wire profile. Missing limits block release. Reject stale, missing or
inconsistent durable state against an independently current policy and
counter authority at startup and restore. If freshness cannot be established,
stay closed and reprovision. Never restore eligibility from a system rollback.

## Evidence required for release

| Boundary | Existing checks | Still required |
|---|---|---|
| Grants | [Verus model and executable decision](verification/README.md), lifecycle tests | Concurrent cancellation and dispatch under real I/O, rollback-resistant storage and rotation |
| Admission | [Lab predicates](../../docs/application-transport/delivery/verification) | Prove parser bounds, replay window updates, nonce uniqueness and failure transitions on shared executable code. Test malformed inputs, crashes at every commit, races and resource exhaustion |
| Silence | [Threat model](../../docs/application-transport/threat-model.md) | Router captures on IPv4 and IPv6 including ICMP, resets, reboot, invalid, revoked, replayed, overloaded and spoofed traffic |
| Handshake | In-memory TLS and separate Noise fixtures | Independent vectors for both roles, transcript and key confirmation, altered fields, truncation, downgrade, cross-service and wrong-key rejection, external protocol review |
| Deployment | [Dependency requirements](../../docs/application-transport/assurance.md) | Review primitives, randomness, erasure, platform bindings and builds on Linux and physical Android, measure actual streaming and battery costs |

Verus checks only the specified model or shared functions. Cryptographic
assumptions, the OS, persistence, scheduling and correspondence to deployed
code require separate evidence. Each row blocks public exposure.

## Fixed controller experiment

See the [integrated hybrid test profile](HYBRID.md) for a concrete in-memory
exchange using these two fixtures. The components below remain independently
testable.

The [test-only Rust controller](src/fixed/mod.rs) starts after admission.
The candidate order is client share, server share, protected client finish,
protected server finish. Each side advances on completion of its own write
or verified receipt of the expected peer flight. Failure, stale grant,
unexpected direction, wrong kind, extra flight or abort retires that controller.
Only then-current grants after all four successes may process records of
1 to 16,384 bytes. This stricter four-flight schedule is separate from the
lab's Noise timing. It adds a protected server acknowledgment.

The controller trusts completion and validity inputs. It has no network
binding, key schedule, transcript or cryptographic adapter. The wire profile
must still define how each event is established and bound to this grant.
See [verification scope](verification/README.md).

## Candidate authenticated datagram fixture

The [test-only frame implementation](src/fixed/frame.rs) uses the optional
OpenSSL test environment for HMAC-SHA-256. It requires a preselected grant,
current directional key and already reserved session. All integers are big
endian. The 42-byte header contains version 1 (one byte), direction (one
byte, 0 client or 1 server), installation ID (16 bytes), grant generation,
session and packet number (eight bytes each, nonzero). Append 1 to 1,126 bytes
of payload and a full 32-byte tag covering header and payload. The datagram
boundary supplies the length. Reject truncated receives before this parser.
Tags authenticate visible contents. The inner protocol must encrypt secrets.

A receiver owns a high-water mark and 64 packet slots per session and
direction. Only a valid tag, current binding and fresh number can change
them. Packet numbers never wrap. A rejected datagram returns no payload.
The caller must destroy both directions on revocation and never reuse a
session after restart. This fixture does not implement initial admission,
storage, key derivation, cryptographic handshake verification or networking.
Only pass reassembled, verified flights to the controller. The performance
lab still uses its earlier 64-byte envelope with synthetic credentials.

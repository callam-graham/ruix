# Native application access — research decisions, 2026-12-30

The [Rust handshake experiment](handshake.md) records provider checks and remaining review requirements.

See the [provider evaluation](providers.md) and [wire checks](../../crates/connect/verification/README.md#wire-headers-and-fuzzing) for the latest test-only work.

Latest work covers [reordering](reordering.md), the [fixed hybrid draft](../../crates/connect/FIXED-DRAFT.md) and the [workspace review](../dependency-review.md).

**Keep deployment on hold.** Of the configurations examined, none has
demonstrated all the [requirements](threat-model.md). The first useful
experiment is complete. Offline credentials work with both pure and hybrid
post-quantum key establishment on Linux. The outstanding question is what
a stranger can make the endpoint do before proving enrollment.

The second experiment compared PQIKpsk1 with PQINpsk1. The latter
reduced first-read work and also changed server trust. Retain both as
research controls. Prefer independent device keys where surviving a
server credential leak matters, and keep offline symmetric authentication
with fresh PQ exchange in scope. Keep DTLS as an interoperability
control. Do not write a new handshake, select a reliability layer, expose a
listener or migrate Selah, Imago or Epistle on this evidence. Existing
HTTP and hybrid policy remain in force. This is research, not a release gate.

## Current implementation decision

The [source review](review.md) records ownership recommendations. The
[stress and integration trials](stress.md) retain stock retransmission
settings and keep public deployment on hold.

See the [timer experiment](timers.md) for loss recovery and the
[hybrid test profile](../../crates/connect/HYBRID.md) for the separate
in-memory handshake and framing integration.

The [v0.1 security contract](../../crates/connect/SPEC.md) fixes the
required behavior. The [carrier comparison](carriers.md), [embedded TCP trials](embedded.md), [WireGuard comparison](sustained.md) and
[dependency review](assurance.md) leave the public transport and handshake
implementation open. Keep the Clatter fixture separate from ruix-connect.

## Symmetric-only follow-up

[Three symmetric experiments](symmetric-lab.md) cover PSK-only DTLS,
OSCORE crash recovery and the KUDOS prototype. A permanent shared key
remains unsuitable as the sole protection for old sessions. Stateful
updates shift trust to erasure and restoration on both endpoints. Keep
offline symmetric authentication plus fresh PQ exchange as the baseline.

## Public admission follow-up

[OpenVPN early admission experiment](early-admission.md) observed zero
UDP replies for missing and foreign wrapping credentials, one reply for
a policy-denied valid credential and successful connections with both
pure and hybrid ML-KEM. Keep this as an isolated reference. It introduces
a tunnel and certificate layer, and the policy hook runs after the cookie.

## Local Rust prototype

[Grant and session lifecycle](lifecycle.md) passed on Linux and Android
API 35 emulation. Revocation closed both phone streams while a sibling
device and another service continued. A repeated valid opening still
elicited a reply without opening a backend. There is no public listener.

## Retries and transport controls

[Concurrency and transport results](transport.md) cover pending revocation,
retry behavior, backpressure and private TCP and QUIC measurements.
Keep Clatter confined to the research fixture.

## Workspace scaffold

[ruix-connect](../../crates/connect/README.md) separates the client and
revocable grant API from the research fixture. It has no Clatter dependency
and ships no public listener. Its optional in-memory TLS adapter exercised
external PSKs with fresh X25519MLKEM768 shares on Linux. Public silence
and Android support for this adapter remain open. The separate
[Verus model](../../crates/connect/verification/README.md) covers grant changes.

## Isolated UDP capture

[Packet counts and design implications](udp.md) cover IPv4 and IPv6,
closed-port controls, fragmentation and the remaining transport work.

## Reliable delivery experiment

[Authenticated datagrams and hybrid Noise](delivery.md) compares KCP,
SCTP and Quinn and records the Linux and Android simulation results.

## Restart and matched transport measurements

[Replay checks and KCP comparison](comparison.md) covers durable session
state, Verus, captured TLS and Noise transfers and implementation review.

## Streaming and rollback

[Bounded streaming, recovery tests and dependency ownership](streaming.md)
records the next-stage results and remaining deployment limits.

## Evidence

- [Recovery decision, handshake walkthrough and 22 DTLS trials](recovery.md)
- [Symmetric credentials, stolen keys and recovery](symmetric-credentials.md)
- [Second experiment, first-read costs and reliable delivery](admission.md)
- [Threat model, enrollment and Epistle](threat-model.md)
- [Protocol and implementation review](review.md)
- [Linux results, Android build and repeatable tests](measurements.md)

A pass below applies only to the named observation. Unknown blocks deployment.
A failed configuration does not rule out every implementation of a standard.

| Configuration | Evidence for first reply | PQ evidence | Remaining cost or decision |
|---|---|---|---|
| Clatter 2.3.0 PQIK | No enrollment check in the measured first read | ML-KEM at both KEM positions | Exclude bare pattern from admission |
| Clatter 2.3.0 PQIKpsk1 | Wrong PSK rejected before generating response in memory. Network silence unknown | ML-KEM and PSK exercised. Full assurances unknown | Review large first flight and implementation before transport work |
| Clatter 2.3.0 PQINpsk1 | Wrong PSK rejected in memory, 2400-byte first flight | No independent server key | Review privacy, PSK custody and fragmentation |
| OpenSSL 4.1.1 DTLS 1.3 external PSK | Failed. Both groups replied without PSK | Confirmed MLKEM768 and X25519MLKEM768 separately | Keep as control |
| Direct TLS/TCP, stock Quinn server | Failed by protocol or implementation behavior | Independent of TLS group | Private performance controls only |
| WireGuard with Rosenpass | Cookie exception under load. Second listener needs separate evidence | Separate PQ exchange | Infrastructure reference only |
| Other projects | Insufficient evidence or later authentication | See review | No production selection |

## Next decision

Pay for one more investigation before building a general client SDK. Obtain
independent review of the exact candidate patterns, PSK handling and library
revision against the threat model. Establish how a recipient selects one
credential with bounded work, what state exists before the first read can
finish and whether untrusted fragments can be handled with bounded memory
on the intended paths. Require evidence of replay policy across restarts,
both directions of identity binding and PQ forward secrecy. The first read
alone settles none of those. Reject the candidate if these cannot be met
without unreviewed protocol changes. Compare any published alternative
against the same tests.

Only after that review, test isolated networking with disposable identities,
then Android and Linux performance. If no design passes, retain private
access and revisit the shortlist. Do not silently weaken the admission
requirement or treat a small user population as evidence of security.

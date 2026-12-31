# Private access for native ruix apps

See the [decisions and reproducible experiments](application-transport/README.md).

Research brief, 2026-12-30. No deployment or change to the current
[application contract](manual/src/building-apps.md) is implied. Compare
pure post-quantum (PQ) and hybrid candidates on the same evidence. An
exception to the current hybrid policy needs a separate design decision.

## Trust boundaries

An administrator provisions each installation in person for one user and
one service. No public registration, pairing, credential recovery or
reenrollment, even temporarily. A lost device is revoked and replaced in
person. Consider unique random 256-bit symmetric credentials as well as
public keys. Document who can impersonate whom if the server's credential
database is copied. Keep credentials out of APKs, logs, backups of app data
and the ruix store. Keep revocation state independent of system generations.

Selah and Imago can authorize a trusted server to process media. For
Epistle, assume a compromised relay must not read family conversations.
Evaluate end-to-end encryption separately, including device verification
in person, group membership changes, offline delivery, attachment keys,
backup recovery, metadata and the effects of device loss. A gateway
credential alone must never authorize a new message decryption device.
Use synthetic data until both reviews pass.

## Decide feasibility before building a transport

1. Trace a connection from the public interface to the first proof of
   enrollment. Record every parser, allocation, expensive operation and
   response before that point, including kernel and firewall responses.
   Require no endpoint response to random traffic or a well-formed first
   flight from a stranger who knows all public parameters. Include version
   negotiation, alerts, cookies and overload. Test stale, replayed and
   revoked credentials separately. Record any exceptions explicitly.
   Silence does not hide traffic from passive observers or prevent floods.
2. Require evidence for mutual PQ authentication, fresh PQ session key
   establishment, protection of recorded sessions after later long-term
   key disclosure, and refusal of weaker negotiation. Check both directions,
   reconnects and resumption. Start with early data and resumption disabled.
   Record exact protocol, implementation revision, enabled features, review
   scope and unresolved assumptions. Packet traces cannot prove these
   cryptographic properties.
3. Reject any design that grants general network access, trusts a client
   claim about its user or service, or requires online enrollment.
   Verify that sibling installations remain independent, cross-service
   requests fail, revocation ends existing streams, and restart and system
   rollback preserve revocation. Fail closed when policy is unavailable.

## First comparisons

- [Clatter](https://github.com/jmlepisto/clatter) exposes
  [PQIK and PSK variants](https://docs.rs/clatter/latest/clatter/all.html).
  Trace when the responder actually verifies the initiator. A familiar
  pattern name is insufficient evidence. Check handshake size, fragmentation
  and state before authentication. Upstream reports no formal audit.
  Estimate the work left for reliable streams and congestion control.
- [DTLS 1.3](https://www.rfc-editor.org/rfc/rfc9147.html) with
  [external PSKs](https://www.rfc-editor.org/rfc/rfc9257.html). Check
  whether one real build supports external PSKs together with mandatory
  ephemeral ML-KEM or hybrid exchange. Check cookie and alert behavior
  before investing in Android integration. DTLS leaves data reliability
  to its caller. [ML-KEM for TLS](https://datatracker.ietf.org/doc/draft-ietf-tls-mlkem/)
  is a specification to track, not evidence of implementation support.
- Use [WireGuard](https://www.wireguard.com/protocol/) with
  [Rosenpass](https://rosenpass.eu/) as a security and complexity reference.
  Include both listeners and the under-load cookie path. Verify behavior
  before the first PQ exchange and when refreshing keys fails.
- Use ordinary TLS over TCP and QUIC as performance controls. A public
  [TCP listener](https://www.rfc-editor.org/rfc/rfc9293.html#section-3.5)
  responds before TLS. [QUIC](https://www.rfc-editor.org/rfc/rfc9000.html)
  can respond before client authentication too. Count any separate admission
  mechanism in the security review. Never allow all clients behind one NAT
  to inherit a single authenticated client's access.

## Evidence and stop conditions

Start with versioned source and specification references. Mark each claim
verified, failed or unknown. Stop investing in a candidate when it fails a
mandatory property. If none qualify, report the gap before proposing new
cryptography or relaxing a requirement.

For plausible candidates, capture both sides of isolated Linux tests with
synthetic credentials. Count replies, bytes, CPU and peak pending state for
unrecognized and authorized clients. Include constrained MTUs, service
restart and concurrent traffic. Record whether failure occurs before any
application data reaches the backend.

Then test a real Android phone and a Linux laptop. Measure cold connection
and seek latency, sustained goodput, playback stalls, thumbnail latency
during uploads, memory, battery and recovery across Wi-Fi/mobile handoff.
Use the same workloads on clean and lossy paths. Compare implementation
size, dependencies, privileged code and ongoing maintenance. Keep existing
HTTP support until comparative results justify changing it.

Deliver a source-backed decision record, repeatable tests and a list of
unresolved risks. A successful prototype permits further evaluation. Require
independent review of new security-critical protocol composition before
using it for sensitive messages.

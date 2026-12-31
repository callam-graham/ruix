# Threat model and acceptance tests

Assume the source, APK, endpoint, service names, public keys and protocol
are known. A stranger can send well-formed traffic, observe connections
and retain recordings. Consider a former member with old credentials, an
enrolled user with a modified app, stolen devices, copied server state,
compromised backends and a future quantum-capable adversary. Trust the
administrator and the physical provisioning interaction. A compromised
endpoint can read its own plaintext. Silence cannot conceal traffic from
a passive observer or prevent access-link saturation.

## What counts as a pass

| Boundary | Evidence required |
|---|---|
| Internet to gateway | No endpoint-generated reply to random or valid unenrolled first flights, including address validation, alerts, version negotiation, overload and service restart. Check IPv4 and IPv6 at the router, including TCP resets and ICMP port errors. Record replays and revoked credentials separately. |
| Work before admission | Inventory kernel and userspace parsing, fragments, bytes retained, timers, crypto operations, credential lookups and privileges. Require explicit resource limits and no application parser or backend work. A silent but expensive server can still be overloaded. |
| Session | Independent protocol evidence for mutual PQ authentication, fresh PQ key establishment, past traffic confidentiality after later long-term key disclosure and ephemeral key erasure, and rejection of weaker modes. Repeat with reconnect, key rotation and every permitted resumption mode. Begin with zero early data and no resumption. |
| Authorization | Bind the authenticated installation to one user and service on the server. Refuse wrong destinations, identity headers, shared-NAT neighbors and access to the LAN. Service enforces object and role permissions. Test a direct backend connection separately. |
| Revocation | Stop established streams and invalidate cached credentials, session tickets and pending requests. Reject reconnects across reboot and generation rollback. Sibling devices remain usable. Missing or stale policy fails closed. |
| Administration | No public pairing, password reset, invitations or recovery. Verify over the public interface and inspect all bound listeners including router services. Existing connections cannot enroll another installation. |

## Offline lifecycle

The administrator verifies the person and target device together, selects
a service and local account, and transfers a public enrollment request or
a fresh per-installation secret through a private physical channel. Verify
the server identity in the same interaction. Check that the intended device
connects before ending the visit. Never retain QR images or put credentials
in the build, APK, logs, telemetry or cloud backup. Record an opaque grant ID,
scope, issuance and revocation dates separately from secret material.
Reinstall, replacement and recovery require a new visit. Routine signed
updates retain the original app data and never grant additional access.

A copied symmetric credential database may enable impersonation in both
directions. A public verification database alone does not grant client
private keys, though write access to authorization records is still critical.
Prefer non-exportable device keys where supported. [Android Keystore](https://developer.android.com/privacy-and-security/keystore)
can protect a wrapping key. An unwrapped PSK or Rust-managed KEM key remains
available to a compromised running app. Keep APK signing authority separate.
Restore revocations from an independently current ledger before admitting
clients after database recovery. A generation rollback alone must never
rewrite it.

## Epistle has a second trust boundary

Assume a hostile relay can read its files, modify its directory, reorder or
withhold messages and log metadata. A compromised gateway must not grant
a new device access to a conversation. Require independent end-to-end
device verification during in-person provisioning, visible membership
changes, authenticated offline delivery, separate attachment protection
and a defined encrypted backup or no-backup policy. Test delayed delivery
around group changes, a revoked phone, a substituted device identity and a
restored backup. Removal cannot erase previously delivered messages.
Record exposure of sender, recipient, IP, timing, size and push metadata.

[Signal PQXDH](https://signal.org/docs/specifications/pqxdh/) documents
classical authentication assumptions. [Signal's post-quantum ratchets](https://signal.org/blog/spqr/)
address ongoing session protection. Neither finding establishes a complete
PQ group identity or recovery design for Epistle. [MLS](https://www.rfc-editor.org/rfc/rfc9420.html)
is a reference for group epochs and removal. Require a separate review of
the exact suite, client library and device lifecycle before sensitive use.

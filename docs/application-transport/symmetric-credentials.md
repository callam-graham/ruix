# What changes when the server knows every installation key?

**Keep symmetric credentials on the shortlist. Avoid using the permanent
enrollment key as the only source of secrecy for recorded sessions.**
In-person enrollment solves initial trust. It does not delete old secrets,
ensure freshness or restore trust after theft.

## Three different compromises

Assume an independent high-entropy PSK per user, installation and service.
Compare it with mutual public-key authentication where each device holds
its private key exclusively and the server has its own signing key and a
registry of pinned client public keys. Assume neither host holds an
enrollment authority capable of silently approving arbitrary new devices.

| What an intruder gets | PSK-only authentication | Independent device keys |
|---|---|---|
| Read-only copy of the server's usable credential records | Can impersonate each copied client and, for symmetric mutual authentication, the server to each affected client | Public verification keys disclose identities and relationships but give no signing authority |
| Server authentication key alone | No separate global key in this example. A master secret that derives all PSKs has fleet-wide impact | Can pose as the server wherever that key is trusted. Cannot authenticate as an existing device to a rebuilt verifier |
| Control of the running gateway | Can lie about users, bypass policy, issue sessions and see traffic terminated there | Same immediate impact. A gateway trusted to assert identities can impersonate users to its backends |
| One phone's Selah key | Can pose as that installation and its matching server with that PSK | Can pose as that installation. Does not give the server's identity |
| Write access to the enrollment registry | Can replace credentials or authorize more devices | Can replace verification keys or authorize more devices |

After a suspected full takeover, rebuild from known-good state, restore
a separately authenticated enrollment and revocation record, invalidate
tickets, sessions and grants, and rotate exposed server credentials.
With copied PSKs, re-enroll every affected installation privately. With
independent client keys, clients may keep their keys if custody and the
registry are trustworthy. They still need an authentic way to trust the
replacement server. If the server also holds device private keys, recovery
secrets or an unrestricted signing authority, much of this advantage goes
away. A backup encrypted under a separately held key has a different risk
from a usable database dump. A hardware module may limit extraction while
a live compromise can still invoke it.

## The recording test

Imagine a family call in January, a passive traffic recording, and theft of
the gateway's credentials in June. Assume no January plaintext survives
on disk and no compromise during the call.

| Design | Consequence of later theft |
|---|---|
| Direct use of a static key | No forward secrecy. One key spans every recording in its scope. Routine reconnects do not help. |
| New traffic keys from the same PSK and public session inputs, or a session key delivered under that PSK | Separates sessions operationally but still lacks forward secrecy against later disclosure of that PSK. |
| Stateful symmetric key evolution with effective erasure at both ends | Can protect prior epochs. Requires crash-safe synchronization, deletion of old copies including backups, and rollback protection. Copying current state compromises future deterministic evolution until fresh secret input arrives. |
| External PSK authentication with a reviewed fresh ephemeral PQ exchange | Can protect completed sessions after PSK theft if the exchange provides forward secrecy and ephemeral secrets are gone. The stolen credential still authorizes future impersonation until revoked. |
| Independent public-key authentication | The same forward secrecy requirement applies. Merely using certificates or encrypting to a static public key does not meet it. |

A public exchange of new random values supplies freshness, but no additional
secret against a recorder who later learns the long-term PSK. Physically
providing many independent one-use secrets is another possible trade. It
requires secure consumption, lost-state handling and replenishment. A seed
that regenerates all previous keys defeats deletion. For ruix especially,
restoring a system generation or an old database must never resurrect
consumed keys. A one-way ratchet cannot recover from copied state by itself.

See [RFC 9257 §6](https://www.rfc-editor.org/rfc/rfc9257.html#section-6),
[TLS 1.3 security properties](https://www.rfc-editor.org/rfc/rfc8446.html#appendix-E)
and [Signal's discussion of symmetric chains](https://signal.org/docs/specifications/doubleratchet/#symmetric-key-ratchet).
These distinctions apply to classical and quantum-capable adversaries alike.

## What simplicity still costs

An opaque identifier can select a device record. It is not proof of
possession and a stable value can link visits. A valid old message is not
evidence of a live peer. Record authentication and replay detection have
different jobs. See [DTLS replay handling](https://www.rfc-editor.org/rfc/rfc9147.html#section-4.5.1).
Even symmetric-only protocols need authenticated framing, direction and
service separation, nonce safety across crashes, rotation, expiry, bounded
state and loss handling. [RFC 5116](https://www.rfc-editor.org/rfc/rfc5116.html#section-3.1)
describes nonce requirements. Avoid inventing a record protocol.

Keep the job of admitting a connection separate from authorizing an
application. If a future reviewed design uses a PSK only to filter traffic
and independently verifies device possession before granting access, a
copied admission key alone should buy only access to the next parser.
That extra layer costs code and another key lifecycle. Do not count it as
an existing property of the lab. For Epistle, [the relay must never hold
the conversation keys](threat-model.md). Transport forward secrecy does not
protect plaintext retained by a server or a compromised endpoint.

See the [symmetric-only tests and recovery requirements](symmetric-lab.md).

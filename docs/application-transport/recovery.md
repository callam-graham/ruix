# Recovery decision and how the exchange works

**Prefer symmetric authentication with a fresh post-quantum exchange for
each full connection.** The extra computation avoids making a synchronized,
non-rollbackable shared secret a prerequisite for every reconnect. Retain
KUDOS as a research comparison. This decision sets a research baseline,
not permission to put OpenSSL's DTLS listener on the Internet.

## One Selah installation

During an in-person visit the phone and gateway receive a unique random
32-byte pre-shared key (PSK). A separate opaque identifier selects a record
binding that installation to one person and service. Treat stable identifiers
as linkable metadata. Someone knowing the identifier alone has no grant.
Only the phone and gateway need the PSK. A clean installation or a lost
credential requires another visit.

The example below describes the external-PSK DTLS 1.3 control with pure
ML-KEM-768. It omits retries, fragmentation and acknowledgments. It is
not a wire specification for a custom handshake.

1. The phone generates a temporary ML-KEM key pair. Its ClientHello
   carries the public encapsulation key, PSK identity and a binder. The
   binder authenticates the relevant portion of the opening transcript
   using the PSK. A replayed opening is not proof the phone is live.
2. The server checks the credential and binder for the selected identity.
   ML-KEM encapsulation to the phone's public key produces a fresh shared
   secret and a ciphertext. The server sends the ciphertext as its key
   share. The phone uses its temporary private key to obtain the same
   secret. Neither side transmits the enrollment PSK or the shared secret.
3. The TLS key schedule incorporates the PSK and fresh shared secret.
   The handshake transcript binds the negotiated parameters. Server and
   client Finished messages confirm possession of the resulting handshake
   secrets. No certificate authority or permanent ML-KEM identity is needed.
   Require completion and an active grant before releasing any service
   data. Do not enable early data, PSK-only fallback or ticket resumption
   in this baseline.
4. Separate symmetric traffic keys protect each direction. Erase temporary
   private and intermediate secrets when finished with them. Discard
   connection keys and replay state on disconnect. A process restart
   abandons the session and starts a full handshake. A routine TLS KeyUpdate
   does not perform a new ML-KEM exchange.

ML-KEM is asymmetric. Authentication here is symmetric. An enrollment
secret copied in June can enable impersonation until revocation. It should
not reveal January traffic from recordings alone if that exchange was
secure and ephemeral secrets were erased. It cannot protect January
plaintext saved by the service. Epistle still needs independent end-to-end
message security. A privileged live compromise can capture plaintext or
keys. Fresh sessions do not evict an intruder holding valid credentials.

Sources include [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final),
[ML-KEM in TLS, draft 11](https://www.ietf.org/archive/id/draft-ietf-tls-mlkem-11.html),
[TLS binders](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.11.2),
[Finished](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.4.4),
[the key schedule](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.1)
and [external PSK guidance](https://www.rfc-editor.org/rfc/rfc9257.html).
NIST standardization of ML-KEM does not standardize every transport
integration or attest to a particular build.

## Reconnect experiment

Run `python3 lab/dtls.py` with OpenSSL 4.1.1, Python assertions enabled.
Both sides start from new processes every trial, using the same disposable
PSK for matching cases. The test checks the selected group, PSK selection,
Finished traces and the client result. It compares the public client and
server key-share fields across two fresh connections per PQ configuration.
For PSK-only it checks that the final ServerHello selected no key share,
even if the client offered groups.

| Group | Positive trials | No credential | Different secret | Client / server share bytes |
|---|---:|---:|---:|---|
| PSK-only control | 2 | 2 refused | 2 refused | None selected |
| MLKEM768 | 4 | 2 refused | 2 refused | 1,184 / 1,088 |
| X25519MLKEM768 | 4 | 2 refused | 2 refused | 1,216 / 1,120 |

Across AES-128-GCM and ChaCha20-Poly1305, all four restart comparisons
showed both shares changing. These are field lengths, not packet sizes.
All twelve refusals produced one received DTLS record each. That alone
fails public silence. A PSK binder is inside ClientHello. A DTLS server may
also answer before admission for [address validation](https://www.rfc-editor.org/rfc/rfc9147.html#section-5.1).
Public share variability cannot prove randomness quality, secret erasure
or forward secrecy. The CLI control uses one synthetic key and no real
user registry. The two suites are experimental controls, not a production
cipher policy.

## Two independent persistence domains

Run `python3 lab/recovery.py`. The model stores **only integer metadata**
in separate SQLite files. It deliberately models a completed symmetric
update by a monotonically advancing epoch. It does not implement KUDOS
or recover actual keys. An external current record is an explicit input
representing an administrative recovery check, not a component of ruix.

| Event observed in the model | Result |
|---|---|
| Client process exits before commit | Both remain at epoch 0 |
| Client exits immediately after commit | Client at 1, server at 0. Neither assumption about the current epoch makes the pair eligible |
| Server also commits | Both at 1, eligible against current policy |
| Only server restored | Epochs disagree. Stop pending recovery |
| Both restored to 0 | Peers agree but the independent epoch check refuses stale state |
| Same snapshot with ephemeral sessions and unchanged grant | Eligible for a new full connection because no session epoch needs restoring |
| Missing authority or superseded grant | Both models refuse access by design |

The experiment demonstrates local commit boundaries and the information
required by a deliberately conservative policy. It does not test power
loss, guarantee physical erasure, or establish that an actual KUDOS
implementation cannot reconcile a partially completed update. The
[previous C sample](symmetric-lab.md) initializes from test vectors.
Successful in-memory updates gave no evidence of durable recovery.
[Stateful KUDOS](https://www.ietf.org/archive/id/draft-ietf-core-oscore-key-update-15.html#section-4.3)
requires persistent state and qualifies its forward secrecy claim by the
original establishment. Do not fall back to no-FS mode during recovery.

## Proposed recovery policy for a small household

- Keep the current grants, revocations and server secrets outside generations.
  Never snapshot live traffic secrets or restore resumable sessions.
  A normal generation switch should read the same mutable state. Refuse
  startup if an older binary cannot enforce the current policy.
- On an ordinary reboot with intact enrollment data, reconnect with a fresh
  handshake. No per-session authority update is required. Store only an
  administrative record of enrollment changes independently of the server
  if selective recovery matters. No duplicate credential secrets are needed
  in this record. A signature on a stale list alone cannot prove currency.
- On a full restore, keep the listener closed until the administrator can
  establish the current set of grants independently. A recovered grant ID
  alone does not authenticate the database contents. If integrity, custody
  or freshness is uncertain, invalidate affected credentials and re-enroll
  in person. If no independent record exists, invalidate all and start
  again. This simple fallback avoids a second online service.
- Keep device credentials out of [Android Auto Backup](https://developer.android.com/identity/data/autobackup)
  and device transfer. Test actual restore behavior on supported phones.
  Replacing a phone creates a new grant. A stale device must not authorize
  its replacement. A compromised gateway requires a clean rebuild and
  replacement of all potentially copied PSKs even when grants are current.

Next evidence needed is a reviewed admission mechanism that meets silence
and resource limits. No new public listener, persistent authentication
service or production cryptographic policy is proposed by this lab.

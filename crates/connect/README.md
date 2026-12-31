# ruix-connect

Ruix Connect aims to let a native Linux or Android app reach one service
in a family homelab. For example, a family member could stream music
from Selah on a phone without installing a VPN client or gaining a route
to the home network. The same person's laptop would have its own grant.
Losing the phone should leave the laptop working.

**Review status.** Draft 1 is an experiment awaiting independent
cryptographic review. There is no public listener or production adapter.
Deployment is deferred until at least Ruix 1.0 and requires a separate
decision. Use synthetic credentials only.

## Operating assumptions

**Enrollment and key distribution happen in person.** The administrator
knows the small group of users, meets each user with their device and
can repeat that process when a device is replaced. The protocol assumes
that this private handoff has already succeeded before the first packet.
It provides no public signup, remote key delivery or network recovery.

* **One grant per app installation, user and service.** The administrator
  provisions a fresh random 32-byte shared secret and an opaque random
  16-byte grant ID. Both sides know the intended server, service and
  grant generation. The ID selects a grant and can be visible on the
  network. Possession of the ID alone authorizes nothing.
* **Provision separately from the app.** Keep the secret out of APKs,
  builds, logs and backups. Signed updates should preserve private app
  data. Reinstalling, replacing a device or suspecting a copied credential
  calls for revocation and fresh in-person provisioning. These are
  requirements for future clients. The lab has no enrollment UI.
* **Trust the administrator, gateway and credential storage.** A copied
  secret permits impersonation of either endpoint for that grant. A
  compromise of the server's credential store can affect every grant
  it holds. The gateway sees plaintext. A chat app such as Epistle needs
  separate end-to-end encryption to keep messages private from the gateway.
* **Treat the network and enrolled clients as untrusted.** The server
  chooses the user and backend from current policy. Selah still decides
  which media that user may access. Revocation must stop further work.
  It cannot recall bytes already delivered.

## How a connection works and why

1. **Check the grant before replying.** In Draft 1 the client sends an
   authenticated opening over UDP. The gateway checks the grant, message
   tags and replay state before expensive key establishment or a reply.
   The goal is silence for unknown or invalid traffic and very little
   code exposed before authentication. UDP lets the application make
   that decision before a transport handshake. Silence does not hide
   traffic patterns or guarantee that the host or router stays silent.
2. **Establish fresh keys for each connection.** In-person distribution
   lets the endpoints authenticate with a pre-shared key without a public
   certificate or enrollment service. A long-lived secret alone would
   leave recorded sessions dependent on its continued secrecy. Draft 1
   combines ephemeral ML-KEM-768 and X25519 and requires confirmation
   from both peers before application data. Post-quantum confidentiality
   and forward secrecy after later credential disclosure are review goals.
3. **Deliver one ordered stream to the service.** The app exchanges bytes
   through a common API. It can choose its own application protocol.
   Browser compatibility and HTTP are optional. The experimental Ruix
   transport handles loss, ordering and congestion without a virtual
   network interface or a full TCP/IP stack. That choice gives Ruix
   responsibility for reliable delivery, fair sharing and shutdown.
4. **Keep replay history across restarts.** Draft 1 gives each attempt a
   random session ID so phones need no durable monotonic counter. The
   server must remember every accepted ID for the grant generation and
   refuse new attempts at capacity. It needs an independently current
   record of storage freshness. The lab simulates this with a separate
   directory. Restoring both directories together can undo that protection.

## Where to start a review

The [review brief](../../docs/application-transport/crypto-review.md)
identifies the exact wire profile, test vectors, open questions and
reproduction steps. Read the [security contract](SPEC.md) with the
[Draft 1 changes](FIXED-DRAFT-1.md), which supersede the earlier client
counter design.

* This crate contains the client API, grant registry and lifecycle tests.
  Its default fixture uses unencrypted in-memory streams.
* The [isolated provider workspace](../../docs/application-transport/providers)
  contains the Draft 1 exchange, independent peers and the
  [ordered transport](../../docs/application-transport/providers/transport/README.md).
  Ruix owns the protocol code and uses existing libraries for cryptographic
  primitives. Keeping the experiments separate limits dependencies in
  the application crate.
* The private TLS adapter below is a comparison. It is never a fallback
  for a failed Draft 1 connection.

## Private TLS experiment

The [hybrid integration test](HYBRID.md) relays this adapter through candidate
authenticated datagrams and the fixed handshake controller in memory.

Run `cargo test --locked -p ruix-connect --features private-tls` on Linux
with OpenSSL development files supporting X25519MLKEM768 (tested on 4.1.1).
`private_tls::pair()` returns two in-process endpoints for Client::connect
and Registry::serve. The [round-trip test](tests/private_tls.rs) checks
both components of the client key share change across connections.

Each endpoint creates a new TLS 1.3 context, restricts the group to
X25519MLKEM768 and selects ChaCha20-Poly1305 with SHA-256. The
[OpenSSL PSK callbacks](https://docs.openssl.org/master/man3/SSL_CTX_set_psk_client_callback/)
supply a distinct offline key. Both sides require PSK selection and a
temporary key share. No certificates, session tickets, early data or
PSK-only key exchange. The callback loses access to the Rust key copy
after the handshake. OpenSSL manages its own internal secret state.

The test PSK identity is a hex SHA-256 digest of a version label, server
ID, generation, installation ID and service. It is linkable across attempts.
TLS may send alerts before authentication. Keep this adapter in memory.
There is no public admission layer or Android TLS build yet.

See the [Verus grant model](verification/README.md) for the revocation
proof, its assumptions and how to run it.

## Application boundary

A trusted local component provisions a different random 32-byte PSK
for each installation and service in person. An opaque 16-byte installation
ID selects the grant. In production, keep the secret out of the build,
logs, backups and protocol messages. The crate zeroizes its owned PSK on
drop. It cannot erase the caller's other copies. Never pass a credential
to an untrusted adapter, which necessarily has access to the secret.

The following example shows the intended application boundary. It uses
one full connection per stream. A future adapter must implement the
security contract before this can be used over a network.

```rust
use ruix_connect::{Client, Installation, Registry, adapter::Adapter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use std::io;

async fn request(client: &Client, outbound: impl Adapter) -> io::Result<u8> {
    let mut stream = client.connect(outbound).await?;
    stream.write_u8(1).await?;
    stream.read_u8().await
}

async fn accept(registry: &Registry, id: Installation, inbound: impl Adapter)
    -> io::Result<()>
{
    registry.serve(id, "selah", inbound, async |identity, stream| {
        // Apply app-specific permissions for identity.user here.
        assert_eq!(identity.service, "selah");
        let op = stream.read_u8().await?;
        stream.write_u8(op).await
    }).await
}
```

### Provisioning and recovery

Use a Tokio runtime with time enabled. For synthetic tests only, start with
`Registry::ephemeral(server, limit)`. Create each credential with the server
ID, nonzero generation, installation ID, exact service name (1–64 UTF-8
bytes without NUL, nonblank) and a unique random 32-byte secret. Call
`grant` once per installation. Duplicate IDs and reused secrets are errors.
Use `rotate(old_id, fresh_credential).await` to preserve the user and
service while moving to a fresh ID, new secret and higher generation.
Revocation retains the ID and SHA-256 fingerprint of the old secret.

For restart tests, build a complete `Policy` off-line with the server ID and
revision, all active credentials and users via `insert`, and all retired IDs
and key fingerprints via `retire`. Discard the whole candidate on any error.
`Registry::restore` compares the expected server and the entire policy head
with an independent `Authority`. The head covers the revision and sorted
bindings, including tombstones. Treat fingerprints and heads as private.
An administrator must stage the recoverable policy before publishing its
head. The authority must compare and durably advance the head atomically.
Run these synchronous storage operations on a dedicated administrative
thread, with exclusive ownership of policy for this server. A rejected or
uncertain advance closes the registry. Call `check_authority().await` when
rechecking freshness and `invalidate().await` on loss of authority. Both
drain work on failure or invalidation. Reconstruct a closed registry only
after reconciliation.

The crate provides the interface and tests with a simulated witness.
There is no production authority, automatic monitoring or durable policy
store. The gateway still needs to bind the provider's consumed session IDs
to the same current grant generation across restart and system rollback.
Never use the restorable snapshot itself to supply its expected head.

### Admission, deadlines and revocation

The registry rejects unknown and wrong-service selectors locally before
calling the adapter's bounded `admit` check. Never serialize a rejection as
a network reply. After admission it reserves one slot per grant and at most
32 globally, including handshakes. A smaller configured limit wins.
Contention returns `WouldBlock` without waiting. The ten-second budget
starts when `serve` is first polled and covers admission and establishment.
Start it at receipt of the opening. Earlier network buffering and fragment
collection remain the transport's responsibility.

The server polls a deadline even during a stalled handler. Only nonempty
reads and writes refresh the 60-second idle budget. Shutdown or observed
EOF starts a five-second close budget. Neither extends the one-hour lifetime.
Client I/O enforces the same deadlines when polled. These Tokio timers
require a yielding runtime. Suspend behavior still needs platform tests.

Await `revoke(id)`, rotation and invalidation from a separate administrative
task. Cancellation wakes the attempt and guarded stream I/O checks it on
each poll. Successful acknowledgement waits for the tracked attempt to
drop, including its handler, stream and permits. Dropping an administrative
future before completion gives no acknowledgement. Keep backend work
inside the handler, carry the identity and generation through to the backend
and drop pending queues on cancellation. Never detach work or await your
own retirement. Already delivered bytes and committed effects remain.

## Transport boundary

The adapter owns mutual external-PSK authentication, fresh X25519MLKEM768
key establishment, binding to the installation and service, confirmation
in both directions, replay and loss handling, bounded resource use and
silent rejection. No PSK-only establishment, tickets or early data. The
typed outcome records a decision made by trusted code. It cannot verify
the decision or confer these properties on an ordinary socket.

Earlier experiments compared QUIC with TCP and TLS for interactive
streams. Neither stock listener passes the public admission
requirement. Verify support for the exact external PSK profile before
adopting a library. The [private benchmark](../../docs/application-transport/transport.md)
used server certificates. QUIC already uses UDP. Only consider optional
unreliable datagrams for replaceable updates such as live position when
an application actually needs them. Keep originals, metadata and chat
on reliable streams. Epistle needs separate end-to-end message security.

Run `cargo test --locked -p ruix-connect`. The Clatter fixture in the
separate research workspace is not linked into this library.

### Earlier QUIC evaluation

The stream control used Quinn 0.11.12 with rustls 0.23.49. In that
revision the [client PSK binder](https://docs.rs/crate/rustls/0.23.49/source/src/client/tls13.rs)
takes a resumption session, and the [server path](https://docs.rs/crate/rustls/0.23.49/source/src/server/tls13.rs)
selects a resumption PSK. No external enrollment PSK API was identified
in those configurations. Do not substitute a resumption ticket or mark a
certificate-only connection as satisfying this adapter contract. Verify
external-PSK binding and rejection behavior before adopting a QUIC backend.

If a future application has time-sensitive data that may be discarded,
evaluate [QUIC DATAGRAM](https://www.rfc-editor.org/rfc/rfc9221.html) as
a separately negotiated capability. No raw UDP socket is exposed here.

### Why TLS can follow silent admission

The test-only [admission experiment](src/private_tls/admission.rs) takes
the client's first TLS record and authenticates those exact bytes, the
installation, service and counter with HMAC-SHA-256 under a separate test
key. After the registry checks the grant, a bounded
[decision](verification/README.md#executable-first-record-decision)
rejects invalid or repeated records before reserving capacity and starting TLS.
Only then does TLS authenticate the inner PSK and negotiate fresh hybrid
keys. Only a completed handshake reaches the service. An outer key alone
can trigger TLS work and responses but cannot authorize application access.

The lab passes a frame in memory and relays subsequent bytes only through
handshake completion. It tests one installation and no restart. The regular
pair() baseline remains ungated. There is no wire format or public socket.
HMAC provides no privacy for the first record. A real transport must also
bind later packets to the admitted exchange, handle loss, fragmentation,
reordering and restart safely, and bound work before reserving scarce
handshake capacity. Never open an IP-wide firewall exception on admission.

A [TCP listener](https://www.rfc-editor.org/rfc/rfc9293.html#section-3.5)
can answer before receiving application bytes. [QUIC Initial protection](https://www.rfc-editor.org/rfc/rfc9001.html#section-5.2)
uses publicly derivable keys. Neither supplies this enrollment check.
Packet-level silence requires a separate test including transport replies
and ICMP. No public transport has been selected.

### Isolated packet test

Run `python3 docs/application-transport/lab/udp.py` from the repository
root on Linux. This opt-in test relays the in-memory handshake over UDP
inside a disposable network namespace. See the [capture report](../../docs/application-transport/udp.md)
for requirements, results and the limits of loopback testing.

### Replay authority laboratory

The [post-review roadmap](../../docs/application-transport/roadmap.md)
explains grants, session IDs and the two-host tests. The isolated Linux
peer uses the registry's `consume_authenticated` callback after the
provider has authenticated the complete opening. This callback trusts its
caller and cannot authenticate a packet. A definite refusal spends no
new ID. A storage error disables this registry. Call `invalidate().await`
to wait for outstanding work before recovery. Keep the synchronous
transaction on a dedicated serial owner outside the packet executor.
The [SurrealKV fixture](../../docs/application-transport/providers/src/handshake/freshness/authority.rs)
is a development dependency of the isolated lab only. It holds the
authoritative set locally for testing. It cannot detect its own rollback.

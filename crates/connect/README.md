# ruix-connect

See the [v0.1 security contract](SPEC.md) for the requirements and open release gates.

Experimental native app library for Linux and Android. No public listener.
The default lifecycle fixture uses unencrypted in-memory streams. Never
supply real credentials to a test adapter.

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

The PSK identity includes the installation ID and service (up to 64 UTF-8
bytes without NUL). It would be observable in a plain ClientHello. TLS
may send alerts before authentication. Keep this adapter in memory.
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

Use a Tokio runtime with time enabled. The registry starts empty. Populate
it only from authenticated current offline policy with Registry::grant.
The administrator can revoke one installation or invalidate the entire
registry when policy is unavailable. No persistence or rollback protection
is included. Replacing even an identical grant cancels its previous work.
Repopulating stale policy after a restart could restore revoked access.

The registry rejects unknown and wrong-service selectors locally before
calling an adapter. Its caller must never translate a rejection into a
network reply. Capacity counts pending and active attempts together.
A full registry returns WouldBlock without queueing. An adapter has ten
seconds to complete a handshake. Both limits are prototype choices.
Revocation wakes waiting futures. Cancellation takes effect when polled,
does not retract delivered bytes and cannot stop blocking or detached work.

## Transport boundary

The adapter owns mutual external-PSK authentication, fresh X25519MLKEM768
key establishment, binding to the installation and service, confirmation
in both directions, replay and loss handling, bounded resource use and
silent rejection. No PSK-only establishment, tickets or early data. The
typed outcome records a decision made by trusted code. It cannot verify
the decision or confer these properties on an ordinary socket.

Evaluate QUIC first for interactive streams and keep TCP with TLS as a
private comparison. Neither stock listener passes the public admission
requirement. Verify support for the exact external PSK profile before
adopting a library. The [private benchmark](../../docs/application-transport/transport.md)
used server certificates. QUIC already uses UDP. Only consider optional
unreliable datagrams for replaceable updates such as live position when
an application actually needs them. Keep originals, metadata and chat
on reliable streams. Epistle needs separate end-to-end message security.

Run `cargo test --locked -p ruix-connect`. The Clatter fixture in the
separate research workspace is not linked into this library.

### Adapter selection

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
key. The registry checks the grant and reserves capacity. A bounded
[decision](verification/README.md#executable-first-record-decision)
rejects invalid or repeated records before the server starts TLS.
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

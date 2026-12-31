# Silent admission on isolated UDP

Run `python3 docs/application-transport/lab/udp.py` at the repository root
on Linux with hybrid OpenSSL, Python 3, util-linux, iproute2 and unprivileged
user and network namespaces. The [runner](lab/udp.py) builds the ignored
[Rust test](../../crates/connect/src/private_tls/admission/udp.rs) before
entering a new network namespace containing only loopback. It captures IP
packets independently with AF_PACKET, including ICMP, through 100 ms after
each process exits. No service is installed. No public interface is bound.

## After the private TLS identity change

The same 60 loopback trials passed on Linux x86-64 with OpenSSL 3.5.7
using the [updated TLS identity](../../crates/connect/HYBRID.md).
Valid exchanges carried 1,565 client bytes, 1,313 server bytes and 64
client bytes. Fragment counts matched the table below. These captures
cover the TLS comparison fixture only.

## Earlier observations on Linux x86-64 with OpenSSL 4.1.1

The 60 trials covered IPv4 and IPv6 at each of three loopback MTUs.
Each family and MTU combination used fresh processes for these cases.

- Eight rejections produced one client datagram each and zero UDP replies
  or ICMP packets. Inputs were empty, short, oversized, unknown installation,
  wrong tag, modified record, already accepted counter and revoked grant.
  The replay case preloads the same valid frame into the gate locally.
  The test also checks that no rejected case advanced the counter.
- A one-byte probe to a closed port produced one ICMP or ICMPv6 error in
  each of six controls. An absent listener can be distinguishable from a
  silent bound socket. A deployment needs firewall handling during downtime.
- Six valid handshakes reached the service callback. UDP payloads in order
  were 1,583 client bytes, 1,313 server bytes and 64 client bytes. The first
  includes a 16-byte selector, an 8-byte counter and a 32-byte tag over the
  first record and its context. The service is fixed locally.
  This framing exists only in the test.

| Loopback MTU | IP packets per valid exchange, either family | Extra fragments |
|---|---:|---:|
| 65536 | 3 | 0 |
| 1500 | 4 | 1 |
| 1280 | 5 | 2 |

The capture counts UDP lengths from initial fragments and counts later
fragments separately. A 1,527-byte TLS record already exceeds the UDP
payload budget at MTU 1500 before admission overhead. At 1280 even the
server flight exceeds the budget. Linux reassembled IP fragments before
the gate could authenticate them. This exposes kernel reassembly work to
strangers. [RFC 8085 §3.2](https://www.rfc-editor.org/rfc/rfc8085#section-3.2)
explains the loss and middlebox risks. Loopback success gives no assurance
of delivery across the Internet.

## What this does and does not establish

The fixture moves bytes between in-memory TLS endpoints using two connected
loopback UDP sockets. It delivers one datagram at a time until the server
verifies the handshake. The server opens its TLS context only after grant,
size, MAC and counter checks. The first record is visible to observers.
Later datagrams rely on a fixed peer and lossless ordering. There is no
general UDP transport, authenticated fragment layer, public routing, mobile
path migration, retransmission, restart-safe replay state or application
data benchmark here. The ignored test runs only on request. The separate
Verus check covers the counter decision, not network behavior.

A valid first packet copied before its original arrives can win the race.
Losing the first reply also matters. Resending the same opening would be
silently rejected by the counter check. A transport must resolve retries,
bounded resource use and address validation before deployment. A port
opened to a source IP would also admit unrelated clients behind that NAT.

## Simplicity decision

Keep the TLS adapter as a private control. On this host the optional feature
added nine distinct packages to the normal Cargo dependency graph (9 to 18
excluding ruix-connect, including proc macros). The dynamically linked
libssl and libcrypto files totalled 7,178,536 bytes. Those libraries can be
shared and include unrelated algorithms. Neither file size nor package
count measures reachable attack surface or incremental Android APK size.

The [TLS 1.3 specification](https://www.rfc-editor.org/rfc/rfc8446#section-1)
requires a reliable ordered stream. OpenSSL handles handshake and record
protection, but this design still needs a transport underneath it. The
[Noise framework](https://noiseprotocol.org/noise.html) allows a narrower
fixed handshake and transport messages. Its use would still leave reliable
streams, congestion control, retransmission and replay policy to a separate
component. WireGuard can leave reliable streams to TCP inside its tunnel.

Our [earlier PQNoise control](admission.md) had a 2,400-byte first message
and a 2,208-byte reply before framing. Its pattern and key configuration
differ from the TLS experiment. These numbers rule out a single ordinary
datagram for that configuration too. They do not rank all Noise patterns.
Clatter stays outside ruix-connect.

Prioritize a comparison of existing transports that can authenticate
bounded datagrams before storing fragments or replying. Test loss of the
first response, reordered fragments, revocation and restart at a 1,200-byte
payload budget. Count which code handles untrusted bytes, which components
need to ship on Android and how much custom reliability code remains.
Avoid writing a reliable UDP stack solely to accommodate stream TLS.

# Admission before TLS — an existing implementation tested

## Decision

OpenVPN 2.7.9 with a per-client **tls-crypt-v2** key is the closest
existing implementation we have run for the *public boundary*. It
demonstrates that a stranger can get no UDP reply while an enrolled
client negotiates fresh ML-KEM. It also illustrates why the order of
checks matters. A credential the local policy rejects can still earn
a cookie. Keep this as a working comparison. Do not adopt a whole VPN
or design a new cryptographic handshake on the strength of this result.

## What happened on the wire

[The isolated lab](lab/admission.py) used a fresh Linux network namespace
with no external interfaces. A loopback UDP relay counted datagrams in
each direction for three seconds per case. The same disposable Ed25519
certificate and key were supplied to both endpoints for every trial to
hold inner TLS credentials constant. Only the client wrapping credential,
policy and key agreement group varied. No user traffic or remote systems
were involved.

| Client condition | Client UDP | Server UDP | Outcome |
|---|---:|---:|---|
| Enrolled, X25519MLKEM768 | 7 | 6 | Connected |
| Issued under a different wrapping key | 2 | 0 | Silent |
| No wrapping credential | 2 | 0 | Silent |
| Valid wrapping credential, verification hook denies | 5 | 1 | Refused after response |
| Enrolled, MLKEM768 | 7 | 6 | Connected |

The admitted cases checked the negotiated TLS group in the server log
and client initialization. Counts can vary with retransmission. No reply
here means no UDP datagram at the relay in this window. It does not
cover ICMP, restarts, IPv6, overload or every input. The deny hook was
a constant refusal standing in for a revoked grant. This did not test
live revocation of a stream. The client without an outer credential
speaks ordinary OpenVPN, not arbitrary Internet protocols.

These are control-channel results. A successful group negotiation does
not make Ed25519 post-quantum or prove a complete PQ mutual authentication
profile. The test uses an extra symmetric control layer, TLS certificates
and TUN interfaces. It does not implement the certificate-free external
PSK design in the [recovery study](recovery.md). No Android embedding or
in-app network stack was tested. [OpenVPN 3](https://github.com/OpenVPN/openvpn3)
is a separate C++ client implementation. Server support in 2.7.9 says
nothing conclusive about its Android build or negotiated groups.

## Why one reply escaped

The [manual](https://build.openvpn.net/man/openvpn-2.7/openvpn.8.html)
describes rejection before the TLS stack. The source pin below shows
where that boundary lies.

1. The [initial UDP check](https://github.com/OpenVPN/openvpn/blob/7b60c2aa34992639691e3a2d651fe27301e2e9d5/src/openvpn/mudp.c#L79-L142)
   calls the lightweight control packet check. A valid modern reset can
   trigger a rate-limited cookie response before allocating a session.
2. [That check](https://github.com/OpenVPN/openvpn/blob/7b60c2aa34992639691e3a2d651fe27301e2e9d5/src/openvpn/ssl_pkt.c#L294-L355)
   passes a null options pointer to control authentication.
3. [Client key extraction](https://github.com/OpenVPN/openvpn/blob/7b60c2aa34992639691e3a2d651fe27301e2e9d5/src/openvpn/tls_crypt.c#L610-L680)
   invokes the configured metadata hook only when the options are present.
   The policy rejection happens later. The cookie does not grant service
   access. It does let a former credential holder observe a live endpoint.

Treat silence for never-enrolled strangers and silence for former users
as distinct tests. Aim for both. A former user already knows where the
service was, so terminating access and revoking all streams remains the
more important property. No relaxation is assumed here.

## Alternatives and what to build

- A [single-packet authorization firewall](https://cipherdyne.org/fwknop/docs/features.html)
  can temporarily allow an address. That would let other devices behind
  the same NAT reach the next parser. Do not use address reachability as
  evidence of a particular installation's identity.
- In OpenSSL, the [ClientHello callback](https://docs.openssl.org/master/man3/SSL_client_hello_get0_ciphers/)
  is early configuration and the [PSK callback](https://docs.openssl.org/master/man3/SSL_CTX_use_psk_identity_hint/)
  looks up candidate keys. Neither callback by itself establishes that the
  sender possesses the selected secret. Dropping alerts alone leaves
  parsing, fragmentation, retries and cookie behavior to investigate.
- WireGuard and the Clatter and DTLS controls are compared in the
  [protocol review](review.md). None of the screened implementations
  demonstrates all requirements together. This is a scoped result, not
  a claim that no implementation exists.

If building a ruix component, first implement the independent grant and
session lifecycle in a local test harness. Give it one authoritative
mapping from installation to user and service. Test denial before any
response, no grants by source IP, two installations sharing one address,
immediate stream closure and a fail-closed restart. Require the transport
adapter to report only cryptographically confirmed peer identities.
Keep enrollment offline. Do not expose a new packet format or combine
an outer authenticator with an inner transport until independent review
establishes how the two identities are bound, how replay is handled and
which code runs before admission. A working reference for silence is
valuable even if the VPN and its device interface are never shipped.

## Repeat

Use a disposable checkout of [OpenVPN 2.7.9](https://github.com/OpenVPN/openvpn/tree/7b60c2aa34992639691e3a2d651fe27301e2e9d5)
with OpenSSL 4.1.1. Build in that checkout, then run the lab from this
directory. No package installation, host routes or public listeners are
needed. Linux user and network namespaces and /dev/net/tun are required.

```sh
# In the pinned OpenVPN checkout
autoreconf -fi
./configure --disable-dco --disable-plugin-auth-pam --disable-pkcs11 --disable-systemd
make -j4
export OPENVPN="$PWD/src/openvpn/openvpn"

# From docs/application-transport in ruix
unshare -Urn sh -ec 'ip link set lo up; python3 lab/admission.py'
```

The harness generates temporary keys, starts both binaries and deletes
the fixtures on exit. Assertions check connection success, group choice,
absence of replies for foreign and missing credentials, and policy-hook
refusal. The number of replies before policy refusal is an observation.

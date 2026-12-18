# Firewall and WireGuard

ruix has three network security services: a firewall, WireGuard tunnels,
and Rosenpass. Rosenpass adds a post-quantum key exchange to WireGuard.
The service types are in `scheme/lib/services/network.scm` and the
packages in `scheme/lib/network-security.scm`. Add the packages to the
operating-system's definitions. Both services need the server kernel,
`linux-6.12.121-server`, which has nf_tables and WireGuard built in.
`scheme/systems/vpn.scm` is a complete example.

## The firewall

```scheme
(service firewall-service-type
         (firewall-configuration
          (allow-tcp 22)
          (on-interface "wg0" (allow-tcp 9100))
          (from-addresses (list "192.168.1.0/24" "fd00::/8") (allow-tcp 8080 8443))
          (nft-rule "tcp dport 25 reject")))
```

Incoming packets are dropped unless the firewall allows them. It allows:

- replies to the machine's own connections;
- loopback;
- essential ICMP and ICMPv6 (including neighbour discovery);
- DHCP replies;
- the rules you give.

Forwarded packets are dropped, and outgoing packets are allowed. Dropped
packets are logged to the kernel log with the prefix `ruix-firewall:`,
at most 10 a second. See them with `dmesg`.

These are the rule forms:

| Form | Allows |
|---|---|
| `(allow-tcp port ...)`, `(allow-udp port ...)` | those destination ports |
| `(on-interface "name" rule ...)` | the rules, only on that interface |
| `(from-addresses (list address ...) rule ...)` | the rules, only from those addresses or networks (IPv4 and IPv6) |
| `(nft-rule "text")` | a raw nftables rule line |

Other service types add their own rules by extending
`firewall-service-type`. For example, `wireguard-service-type` opens its
UDP ports.

The ruleset is written to `/etc/nftables.conf`. It is loaded atomically
at boot, before any service starts, and again at every
`ruix system switch` or deploy. If it fails to load,
`/etc/nftables-fallback.conf` is loaded instead. The fallback allows
only loopback and replies, so the machine fails closed.

## WireGuard and Rosenpass

```scheme
(include-text peer-rosenpass-key "peer.rosenpass.b64")

(service wireguard-service-type
         (wireguard-interface "wg0" (list "10.77.0.1/24") 51820
           (list (wireguard-peer "peer" "<the peer's WireGuard public key>"
                                 (list "10.77.0.2/32")
                                 (peer-endpoint "peer.example.org:51820")
                                 (persistent-keepalive 25)
                                 (rosenpass-peer peer-rosenpass-key "peer.example.org:9999")))
           (rosenpass-port 9999)))
```

Peers are declared in each machine's operating-system. There is no
coordination server, so the channel is the list of machines. The
reasons are in `docs/mesh-review.md`.

The one-shot service `wireguard-wg0` sets up the interface:

1. Creates the interface.
2. Sets its private key and port.
3. Adds its peers.
4. Sets its addresses.
5. Adds routes to the peers' allowed IPs.

`(rosenpass-port N)` also starts the service `rosenpass-wg0`, which runs
Rosenpass as its own account with only `CAP_NET_ADMIN`. It works like
this:

- Every two minutes, Rosenpass exchanges a key with each peer that has a
  `rosenpass-peer`, using Classic McEliece and Kyber.
- It sets that key as WireGuard's preshared key for the peer.
- Until the first exchange, such a peer has a random preshared key. No
  traffic passes the tunnel without the post-quantum key.

Generate the keys on your own machine, then send them with
`ruix deploy --secrets DIR`. They never enter the store. A running
service keeps the keys it read, so after replacing them, restart it
(`ruix ctl restart rosenpass-wg0` or `wireguard-wg0`).

| Secret (under `DIR`) | Made by |
|---|---|
| `wireguard/wg0.key` | `wg genkey` (the peers get `wg pubkey < wg0.key`) |
| `rosenpass-wg0/secret-key`, `rosenpass-wg0/public-key` | `rosenpass gen-keys --secret-key secret-key --public-key public-key` |

A Rosenpass public key is 524,160 bytes. Give it to the machine's peers
as base64 text (`base64 -w0 public-key > peer.rosenpass.b64`) and read
it with `include-text`, as above. Only one WireGuard interface per
machine can use Rosenpass for now.

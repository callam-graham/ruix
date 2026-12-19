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

Forwarded packets are dropped unless a forward rule allows them (see
[Routers](router.md)), and outgoing packets are allowed. Dropped
packets are logged to the kernel log with the prefix `ruix-firewall:`,
at most 10 a second. See them with `dmesg`.

These are the rule forms:

| Form | Allows |
|---|---|
| `(allow-tcp port ...)`, `(allow-udp port ...)` | those destination ports |
| `(on-interface "name" rule ...)` | the rules, only on that interface |
| `(from-addresses (list address ...) rule ...)` | the rules, only from those addresses or networks (IPv4 and IPv6) |
| `(nft-rule "text")` | a raw nftables rule line |
| `(forward rule ...)` | the rules, for forwarded packets ([Routers](router.md)) |
| `(to-interface "name" rule ...)` | the rules, only leaving by that interface (with `forward`) |
| `(allow-all)` | everything the enclosing forms match |
| `(masquerade "name")` | source NAT for what leaves by that interface |
| `(port-forward "name" "tcp" port address [to-port])` | forwards a port arriving on that interface to a machine behind it |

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

Each machine declares its own peers in its operating-system, as with
Guix's `wireguard-service-type`. There is no coordination server: a
machine's peers change when its configuration does, through the same
signed channel and `ruix deploy` as the rest of it. The reasons are in
`docs/mesh-review.md`.

Every peer must have a post-quantum preshared key, and an interface with
a peer that has none is refused when the system is evaluated. A peer has
one of:

- `(rosenpass-peer KEY ENDPOINT)`: Rosenpass exchanges the key, and
  replaces it every two minutes (below). Both ends must run Rosenpass,
  as ruix machines can. Leave out the endpoint for a peer that roams
  (a laptop, from the router's side): Rosenpass then answers it at the
  address its messages come from.
- `(preshared-key)`: a static key, the secret
  `wireguard/<interface>/<peer>.psk`, entered on the device too. This is
  for devices that cannot run Rosenpass, such as phones. It protects
  recorded traffic from a future quantum computer, but is not replaced
  unless you replace it.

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
| `wireguard/wg0.key` | `ruix wireguard keypair --secrets DIR --interface wg0`, which prints the public key for the peers (or `wg genkey`) |
| `wireguard/wg0/<peer>.psk` | `ruix wireguard peer` (below), or `wg genpsk` |
| `rosenpass-wg0/secret-key`, `rosenpass-wg0/public-key` | `rosenpass gen-keys --secret-key secret-key --public-key public-key` |

A Rosenpass public key is 524,160 bytes. Give it to the machine's peers
as base64 text (`base64 -w0 public-key > peer.rosenpass.b64`) and read
it with `include-text`, as above. Only one WireGuard interface per
machine can use Rosenpass for now.

### Peers named by host name

A machine away from home names the router by its dynamic DNS name
(`peer-endpoint "vpn.example.dedyn.io:51820"`, and the same name in
`rosenpass-peer`). WireGuard and Rosenpass look a name up only once, so
when the router's address changes they keep sending to the old one.
ruix's version of wireguard-tools' `reresolve-dns.sh` follows the name.
For an interface with such peers, the service `wireguard-wg0-endpoints`
(`ruix wireguard watch`) works like this:

- Every 30 seconds (`(endpoint-refresh-interval N)` on the interface),
  each named peer without a handshake in the last 135 seconds is looked
  up again. If its endpoint is not one of the addresses found, the
  endpoint changes. A peer that answers is left alone: WireGuard follows
  a peer that moves by itself.
- Rosenpass is restarted when its peer's addresses change, or when it
  stopped because the name could not be found at boot.
- The interface comes up without waiting for DNS; the watcher sets the
  named endpoints once they resolve.

Set `(persistent-keepalive 25)` on such peers so that the tunnel shakes
hands regularly and a lost router is noticed. Phones' WireGuard apps
look names up again themselves.

## Phones and other devices

`ruix wireguard peer` sets up a device that connects to a ruix machine,
such as a phone with the WireGuard app:

```sh
ruix wireguard keypair --secrets DIR --interface wg0     # once, for the server
ruix wireguard peer phone --secrets DIR --interface wg0 \
    --address 10.8.0.2/32 --endpoint vpn.example.org:51820 --dns 10.8.0.1 --qr
```

It makes the device's key pair and a preshared key, and then:

- writes the device's configuration to `phone.conf` (`--out` chooses the
  directory). Its private key is only there;
- writes the preshared key to `DIR/wireguard/wg0/phone.psk`, to send with
  `ruix deploy --secrets DIR`;
- prints the peer to add to the server's `wireguard-interface`:

  ```scheme
  (wireguard-peer "phone" "<the phone's public key>" (list "10.8.0.2/32") (preshared-key))
  ```

- with `--qr`, prints the configuration as a QR code, which the WireGuard
  app scans. The code holds the device's private key, so treat it like
  one.

The device sends all its traffic through the tunnel unless
`--allowed-ips` says otherwise (for example `--allowed-ips
192.168.10.0/24,10.8.0.0/24` for the home network only). `--keepalive
25` keeps a connection open through NAT. The server's public key is
read from `DIR/wireguard/wg0.key`, or given with `--server-public-key`.
Neither command replaces an existing file.

# Routers

A ruix machine can route: several interfaces, VLANs and bridges,
forwarding with NAT and port forwards, and WireGuard for remote devices.
`scheme/systems/router.scm` is a complete example: a router behind an
ISP's router, with its LAN, a VLAN for IoT devices and WireGuard for
phones.

## Networking with several interfaces

`networking-service-type` (`scheme/lib/services/base.scm`) configures
every interface of the machine. It replaces `static-networking-service-type`
and `dhcp-client-service-type`, which handle one interface each.

```scheme
(service networking-service-type
         (networking-configuration
          (network-interface "wan" (interface-mac "aa:bb:cc:00:00:01") (interface-dhcp))
          (network-interface "lan" (interface-mac "aa:bb:cc:00:00:02")
                             (interface-addresses "192.168.10.1/24" "fd10::1/64"))
          (network-vlan "iot" "lan" 20 (interface-addresses "192.168.20.1/24"))
          (network-bridge "br0" (list "lan1" "lan2") (interface-addresses "10.1.0.1/24"))
          (network-route "10.9.0.0/16" "192.168.10.254")
          (name-servers "127.0.0.1")
          (ip-forwarding)))
```

| Form | Meaning |
|---|---|
| `(network-interface "name" option ...)` | a physical interface |
| `(network-vlan "name" "parent" id option ...)` | a VLAN (802.1Q) on another interface |
| `(network-bridge "name" (list "member" ...) option ...)` | a bridge of several interfaces |
| `(network-route "destination" "gateway")` | a static route |
| `(name-servers "address" ...)` | the machine's DNS servers |
| `(ip-forwarding)` | forward IPv4 and IPv6 between interfaces |

The options of interfaces, VLANs and bridges are:

| Option | Meaning |
|---|---|
| `(interface-mac "aa:bb:...")` | give this name to the interface with that MAC address |
| `(interface-addresses "a.b.c.d/prefix" ...)` | static addresses (IPv4 and IPv6) |
| `(interface-dhcp)` | take an address and default route by DHCP |
| `(interface-mtu n)` | the MTU |

The kernel names interfaces `eth0`, `eth1` and so on in the order it
finds them, and that order can change. On a machine with several
interfaces, give each one its MAC address and a name of your own, such
as `wan` and `lan`. Don't pick a kernel name like `eth1`, which might
belong to another interface at the time.

The one-shot service `networking` renames the interfaces, creates bridges
and VLANs, adds addresses and routes, and brings the links up. Each
interface with `(interface-dhcp)` gets its own DHCP client service,
`dhcp-<name>`. Its lease's DNS servers go to `/etc/resolv.conf` only when
the configuration has no `name-servers`. A router usually runs its own
resolver and lists itself.

With `(ip-forwarding)`, the machine forwards between its interfaces, and
interfaces with DHCP keep accepting IPv6 router advertisements. The
firewall still decides what is forwarded.

## Forwarding and NAT

The firewall drops forwarded packets unless a forward rule allows them.
Replies to forwarded connections are always allowed.

```scheme
(service firewall-service-type
         (firewall-configuration
          (on-interface "lan" (allow-tcp 22))
          (forward (on-interface "lan" (allow-all))
                   (on-interface "wg0" (allow-all))
                   (on-interface "iot" (to-interface "wan" (allow-all))))
          (masquerade "wan")
          (port-forward "wan" "tcp" 8443 "192.168.10.5" 443)))
```

- `(forward rule ...)`: the rules apply to forwarded packets. Inside
  it, `on-interface` matches where a packet comes in and `to-interface`
  where it goes out.
- `(masquerade "wan")`: what leaves by `wan` takes `wan`'s address
  (source NAT), so the machines behind the router share it.
- `(port-forward "wan" "tcp" 8443 "192.168.10.5" 443)`: connections to
  port 8443 on `wan` go to port 443 on 192.168.10.5, and are let through
  the forward chain. Without the last argument, the port stays the same.

Forwarded packets that are dropped are logged with the prefix
`ruix-firewall-forward:`.

## DHCP and DNS

dnsmasq and Unbound serve the router's networks
(`scheme/lib/services/router.scm`; add `network-services`, from
`scheme/lib/network-services.scm`, to the operating-system's
definitions).

```scheme
(service unbound-service-type
         (unbound-configuration
          (unbound-listen "127.0.0.1" "127.0.0.1@5335")))
(service dnsmasq-service-type
         (dnsmasq-configuration
          (dnsmasq-interfaces "lan" "iot")
          (dhcp-range "192.168.10.100" "192.168.10.200" "12h")
          (dhcp-range "192.168.20.100" "192.168.20.200" "12h")
          (dhcp-host "aa:bb:cc:dd:ee:ff" "192.168.10.5" "nas")
          (router-advertisements "lan")
          (local-domain "home.arpa")
          (dns-upstream "127.0.0.1#5335")))
```

dnsmasq runs as its own account. It hands out addresses on its
interfaces, each range on the interface whose network holds it, and
answers their DNS queries:

- names of the LAN's machines, from their leases and `dhcp-host`
  reservations, under the local domain (`nas.home.arpa`);
- everything else from its upstream, here Unbound.

| Form | Meaning |
|---|---|
| `(dnsmasq-interfaces "name" ...)` | the interfaces to serve (required) |
| `(dhcp-range "start" "end" "lease")` | addresses to hand out, and for how long |
| `(dhcp-host "mac" "address" "name")` | a fixed address and name for one machine |
| `(router-advertisements "name" ...)` | IPv6 addresses for those interfaces' machines, from the interfaces' prefixes (SLAAC) |
| `(local-domain "name")` | the domain of the LAN's names (`home.arpa` is reserved for this) |
| `(dns-upstream "address[#port]" ...)` | where other queries go |
| `(dnsmasq-without-dns "address" ...)` | DHCP only, announcing those DNS servers |
| `(dnsmasq-option "text")` | a raw line of `dnsmasq.conf` |

The firewall is opened for DHCP, DHCPv6, DNS and router solicitations on
dnsmasq's interfaces. Leases are kept in `/var/lib/dnsmasq/leases`.

Unbound runs as its own account. It is a recursive resolver: it asks the
root servers and those they point to, not your ISP's resolver, and checks
DNSSEC signatures. Its trust in the root zone starts from the root's key
signing keys and is kept up to date in `/var/lib/unbound/root.key`. By
default it listens on 127.0.0.1 and ::1 port 53, for the router itself
(`(name-servers "127.0.0.1")`).

| Form | Meaning |
|---|---|
| `(unbound-listen "address[@port]" ...)` | where to listen |
| `(unbound-allow "network" ...)` | networks allowed to query (loopback always is) |
| `(unbound-forward-tls "address@853#name" ...)` | send every query over TLS to these resolvers instead of resolving itself |
| `(unbound-option "text")` | a raw line of Unbound's `server:` section |

To have Unbound serve a network directly instead of through dnsmasq, list
the router's address on it in `unbound-listen`, the network in
`unbound-allow`, and open port 53 on that interface in the firewall.

## Behind an ISP's router

If the ISP's router has no bridge mode, the ruix router can sit behind
it:

- the ruix router's `wan` takes an address from the ISP's router by DHCP;
- the ISP's router forwards WireGuard's UDP port to that address. Give
  the ruix router a fixed address there (a DHCP reservation), so the
  forward keeps working;
- every other machine connects to the ruix router's LAN.

Traffic from the LAN is translated twice, once by each router (double
NAT). That is fine for browsing, streaming and WireGuard. Some things
work less well:

- Incoming connections need a forward on both routers. Automatic port
  opening (UPnP) only reaches the inner one, so some games and
  peer-to-peer calls report a "strict" NAT.
- The ruix router's WAN address is private, so it cannot see its public
  address itself (dynamic DNS asks an HTTPS echo instead, below).
- Machines at home connecting to the router's public name rely on the
  ISP router sending the traffic back in (NAT loopback), which many do
  badly. Split-horizon DNS (below) avoids that.

Some ISP routers have an "advanced DMZ" (Bell's Giga Hub calls it that):
the chosen device gets the public address itself by DHCP, and the ISP
router stops translating for it. The ruix router's `wan` keeps
`(interface-dhcp)` and simply receives the public address, and the
problems above go away. Turn off the ISP router's Wi-Fi then: devices
still on it stay behind its own NAT. A plain DMZ only forwards every
incoming connection to one address: it saves writing forwards, but the
traffic is still translated twice.

## Dynamic DNS

ISPs change home addresses from time to time. Remote devices find the
router by a name that `dynamic-dns-service-type` keeps at its public
address:

```scheme
(service dynamic-dns-service-type
         (dynamic-dns-configuration
          (ddns-hostname "vpn.example.dedyn.io")
          (ddns-desec)
          (ddns-interface "wan")))
```

The service `dynamic-dns` (`ruix ddns`, as its own account) checks the
address every five minutes (`(ddns-interval SECONDS)`) and updates the
record when it changes. The address is `wan`'s when that is public (an
advanced DMZ), else the one an HTTPS echo reports: the address the ISP
router translates to. `(ddns-ipv6-interface "lan")` also keeps an AAAA
record at a global IPv6 address of that interface.

| Provider | Form | Token |
|---|---|---|
| [deSEC](https://desec.io) (free, with DNSSEC; names under `dedyn.io` or your own domain) | `(ddns-desec)` | a deSEC token |
| Cloudflare | `(ddns-cloudflare "<zone ID>")`; create the record once first | an API token allowed to edit the zone's DNS |
| any dyndns2 service | `(ddns-dyndns2 "https://..." ["<username>"])`; the username defaults to the host name | its password or token |

The token is the secret `dynamic-dns/token`, sent with `ruix deploy
--secrets DIR`. Updates go over TLS that prefers a post-quantum key
exchange; plain HTTP is refused (`(ddns-insecure-http)` exists only for
tests).

### Split-horizon DNS

At home, the router's own name should lead to its LAN address rather
than out and back through the ISP router:

```scheme
(service unbound-service-type
         (unbound-configuration
          (unbound-listen "127.0.0.1" "::1" "127.0.0.1@5335")
          (unbound-local-address "vpn.example.dedyn.io" "192.168.10.1")))
```

dnsmasq passes the name to Unbound, which answers with `192.168.10.1` on
the LAN, while the rest of the world sees the public address. A laptop
whose WireGuard peer is `vpn.example.dedyn.io:51820` then works the same
at home and away (see [moving endpoints](network.md#peers-named-by-host-name)).

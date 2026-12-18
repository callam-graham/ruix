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
NAT). That is fine for browsing, streaming and WireGuard. It gets in the
way of things that need incoming connections without a forward, such as
some games and peer-to-peer calls. Forwarding only the ports you need,
or the ISP router's DMZ setting pointing at the ruix router, avoids most
of it.

Your public address can change. Phones connect to an endpoint, so use a
DNS name that follows the address (dynamic DNS) if your ISP does not give
a fixed address.

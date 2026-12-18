# Mesh coordination for WireGuard (Phase 24 review, 2026-12-17)

Phase 24 asked how ruix machines should find and trust each other on a
WireGuard network: through a coordination service (innernet and the like),
or with peers declared in each machine's operating-system. This records
what was compared and what ruix does.

## What a mesh needs

- Each machine's WireGuard public key, its tunnel address, and an endpoint
  where it can be reached.
- A post-quantum preshared key between each pair of peers. WireGuard's own
  handshake (X25519) is classical. Rosenpass adds the post-quantum key,
  and needs each peer's Rosenpass public key (524,160 bytes, Classic
  McEliece) and its Rosenpass endpoint.
- A way to add and remove machines, and to revoke one.

## Options

| | How peers are known | Post-quantum | Server | Fit with ruix |
|---|---|---|---|---|
| innernet (Rust) | a coordination server hands out peers and addresses over the tunnel | no: WireGuard only, no Rosenpass | yes, holding the network's state | its state lives outside the channel; adds a server to keep available and secure |
| Tailscale / Headscale (Go) | a control server distributes keys; NAT traversal through DERP relays | no | yes | classical keys only; Go; a control plane outside the channel |
| NetBird, Nebula (Go) | a management server, or a certificate authority (Nebula) | no | yes (or a CA) | classical; Nebula is not WireGuard |
| Declared peers | each machine's operating-system lists its own peers (keys, addresses, endpoints) | yes: Rosenpass keys, or static preshared keys, are declared too | none | each machine's configuration, in a signed and versioned channel, holds its peers; deploy delivers it |

No coordination service found supports Rosenpass or another post-quantum
exchange. ruix requires post-quantum key exchange, so a coordination
service would only be acceptable as an address book with Rosenpass on
top. It would then duplicate what the channel already does: signed,
versioned configuration delivered by `ruix deploy`.

## Decision

ruix uses **declared peers**, as Guix's `wireguard-service-type` does.
Each machine's `wireguard-interface` lists the peers that machine
accepts; there is no shared list (`scheme/lib/services/network.scm`).
Every peer needs a post-quantum preshared key: `rosenpass-peer` adds a
peer's Rosenpass public key and endpoint, and `preshared-key` a static
key for devices that cannot run Rosenpass, such as phones (2026-12-18).
A typical homelab has one ruix router listing its remote devices, made
with `ruix wireguard peer`.

- **Public keys:** both kinds of public key go in the channel. Rosenpass's
  is base64 text, read with `include-text`.
- **Private keys:** these are secrets, sent with `ruix deploy --secrets`,
  and are never in the store.
- **Adding or revoking a peer:** this is a commit to the configuration
  of each machine that lists it, then a deploy. A revoked peer's keys
  stop working as soon as those machines switch generations.

The trade-offs are accepted for homelab scale, a few machines:

- **No NAT traversal:** each pair needs at least one reachable endpoint, or
  a machine both can reach (`persistent-keepalive` keeps NAT mappings
  open).
- **A full mesh grows with the number of machines:** if every machine
  must reach every other directly, each declares all the others,
  n×(n−1) entries in all. A hub (one router listing the devices) needs
  only one entry per device. A shared Steel definition
  listing the machines, from which each operating-system takes the others,
  keeps it to one list (the private homelab channel can do this today).

This is revisited if ruix needs NAT traversal or tens of machines: a
coordination service in Rust that only publishes signed peer records,
with Rosenpass still doing the key exchange, would be the direction.

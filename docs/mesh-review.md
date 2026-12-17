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
| Declared peers | each machine's operating-system lists its peers (keys, addresses, endpoints) | yes: Rosenpass keys are declared too | none | the channel is the source of truth, signed and versioned; deploy is the distribution |

No coordination service found supports Rosenpass or another post-quantum
exchange. ruix requires post-quantum key exchange, so a coordination
service would only be acceptable as an address book with Rosenpass on
top. It would then duplicate what the channel already does: signed,
versioned configuration delivered by `ruix deploy`.

## Decision

ruix uses **declared peers**. A machine's `wireguard-interface` lists its
peers, and `rosenpass-peer` adds a peer's Rosenpass public key and
endpoint (`scheme/lib/services/network.scm`).

- **Public keys:** both kinds of public key go in the channel. Rosenpass's
  is base64 text, read with `include-text`.
- **Private keys:** these are secrets, sent with `ruix deploy --secrets`,
  and are never in the store.
- **Adding or revoking a machine:** this is a channel commit, deployed to
  every machine. A revoked machine's keys stop working as soon as its
  peers switch generations.

The trade-offs are accepted for homelab scale, a few machines:

- **No NAT traversal:** each pair needs at least one reachable endpoint, or
  a machine both can reach (`persistent-keepalive` keeps NAT mappings
  open).
- **Configuration grows with the number of machines:** every machine
  declares every peer, n×(n−1) entries in all. A shared Steel definition
  listing the machines, from which each operating-system takes the others,
  keeps it to one list (the private homelab channel can do this today).

This is revisited if ruix needs NAT traversal or tens of machines: a
coordination service in Rust that only publishes signed peer records,
with Rosenpass still doing the key exchange, would be the direction.

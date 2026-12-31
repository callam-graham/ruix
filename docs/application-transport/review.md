# What ruix-connect should own

**Keep the pinned TCP implementation in the lab. Keep hybrid TLS as the
reference.** Own grant policy, bounded framing, resource accounting and
cancellation in ruix. Continue using maintained implementations of TCP
and cryptographic primitives. Neither the current driver nor an independent
handshake is ready for deployment.

This review covers the ruix-connect crate, the delivery harness and selected
paths of the locked smoltcp source. It does not certify the full dependency
tree, Android builds, native OpenSSL, the whole ruix distribution or upstream
maintainers. The [acceptance criteria](assurance.md) remain release gates.

## Findings by trust boundary

| Code reached | Finding | Decision |
|---|---|---|
| Internet to outer frame | The [receiver](../../crates/connect/src/fixed/envelope.rs) checks size, verifies a full HMAC and checks binding before changing its window. OpenSSL HMAC and its bindings are reachable by strangers. The harness preselects a key and allocates a signer per packet. | Keep the format and replay rules local. Use a reviewed MAC implementation. Measure hostile load, enforce aggregate budgets and prove lookup bounds before adding a public path. |
| Valid outer key to TCP | A modified enrolled app can supply traffic to smoltcp before TLS has confirmed the session. An opaque ID alone does not reach that parser. | Enforce the [flow filter](delivery/src/flow.rs) outside the stack. Retain a separate unprivileged process with no LAN route or backend credentials as the deployment target. |
| TCP to authenticated stream | The [lab](delivery/src/tls.rs) trusts OpenSSL for the binder, hybrid exchange, transcript and record authentication. The PSK identity exposes the service in ClientHello. The four controller events assume a successful provider operation. | Delegate TLS and primitive operations. Own scope binding and authorization. Replace clear service names with opaque identity mappings before deployment. |
| Session to backend | The [registry](../../crates/connect/src/registry.rs) limits active tasks and cancels on grant replacement. Cancellation is cooperative. It cannot retract external effects or stop independent tasks. | Keep grant generations, service selection and revocation local. Require a current grant before every dispatch, durable recovery and explicit handling of in-flight operations. |
| Harness to production | Synthetic secrets, fixed IDs, epoch and session, test-only assertions, preallocated peers, known record lengths and controller success flags are lab assumptions. The relay uses the sender's flight length to drive receiver reads. | Do not deploy this harness. Require independent endpoints, live policy, fresh durable state, streaming parsing, fail-closed errors, bounded queues, address validation and proof of silence at the router. |

### Pinned smoltcp review

The [lockfile](delivery/Cargo.lock) pins 0.14.0 (0BSD), archive SHA-256
`b6f8b28ad56c6e35524a37dd492af5d1a47e31e1a4d175cd12f89c075f01980f`.
Cargo's packaged VCS metadata identifies commit
`cbfe05f835cfc75bf781addc1c0eb2e1a0df1ea3`. Review the exact packaged
source again on changes. The [upstream changelog](https://github.com/smoltcp-rs/smoltcp/blob/cbfe05f835cfc75bf781addc1c0eb2e1a0df1ea3/CHANGELOG.md)
records parser and panic fixes in 0.13.1 and substantial congestion control,
option parsing and retransmission changes in 0.14.0. Active work in exactly
the code we depend on warrants regression tests on every update. This review
established no independent audit covering the selected configuration.

* **Build.** Defaults are off. The [inventory](delivery/inventory.txt) includes
  std, alloc, IP medium, IPv4, TCP and both Reno and CUBIC. The latter can be
  dropped once a controller is chosen. No raw OS socket, TUN/TAP, Ethernet,
  DHCP, DNS or IP fragmentation features. The crate denies unsafe code at
  its root but permits exceptions. The OS device modules containing unsafe
  operations were outside this build. This does not cover dependencies.
  The [build script](https://github.com/smoltcp-rs/smoltcp/blob/cbfe05f835cfc75bf781addc1c0eb2e1a0df1ea3/build.rs)
  reads SMOLTCP_* settings and generates configuration. The inventory check
  now rejects those environment overrides. Pin the build environment too.
* **Ingress.** Reviewed src/wire/ipv4.rs and src/wire/tcp.rs length checks,
  option parsing entry points and src/iface/interface/{ipv4,tcp}.rs dispatch.
  The synthetic link needs one IPv4/TCP flow. The added filter checks version,
  header sizes, exact length, fragment flags and offset, addresses, protocol,
  and ports before creating a host. TCP options, checksums, sequence handling,
  ACKs, reassembly and responses still depend on upstream code. A valid but
  disallowed frame consumes its replay number. Test rejection and no server
  allocation separately from malformed outer packets.
* **Scheduling.** [Interface::poll](https://github.com/smoltcp-rs/smoltcp/blob/cbfe05f835cfc75bf781addc1c0eb2e1a0df1ea3/src/iface/interface/mod.rs)
  drains its input queue. Our device supplies one packet per poll. The driver
  now yields after 64 receives per side per tick. That is not a global CPU
  bound. Replace output assertions with backpressure and require fairness
  across grants. The deterministic default seed is only for the fixture.
  Supply distinct seeds in real deployments.
* **Recovery.** Reviewed src/socket/tcp.rs timer floor, retransmission and
  socket timeout paths. The [stress trials](stress.md) show why a private
  timer patch is risky. Keep upstream behavior pending a supported solution.
  A fork would require tracking upstream fixes and testing congestion
  fairness, reordering and loss on every merge. A fresh TCP implementation
  transfers all of those obligations to ruix.

## Would a small Rust handshake help?

[The graph projection](delivery/ownership.py) counts distinct normal and
build package versions for Linux x86-64. Each comparison includes the same
eight-package smoltcp closure and excludes the harness, KCP and unrelated
controls. OpenSSL bindings plus TCP total 24. The Noise reference plus TCP
and HMAC totals 52. Keeping the selected Rust primitives, HMAC and TCP while
removing the Clatter protocol wrapper projects 45. This last figure assumes
no extra packages for the replacement. Cargo counts omit libssl, libcrypto,
the platform RNG, the cost of native builds and our own code.

| Option | Work that stays with ruix | Evidence still needed |
|---|---|---|
| Fixed TLS profile | Admission, provider configuration, PSK handling, identity binding, confirmation and lifecycle | Provider and native source review, independent interoperability, Android packaging and secret lifetime tests |
| Fixed Rust composition using managed primitives | All the above policy plus wire grammar, transcript hashing, KEM/DH combination, confirmation, AEAD sequencing, key limits, close semantics and error behavior | Versioned spec, independent cryptographic analysis, independent vectors for both roles, cross-implementation tests and ongoing review owner |
| Build our own primitives or TCP stack | Entire implementation and maintenance burden | No demonstrated requirement justifies this work |

The [TLS key schedule](https://www.rfc-editor.org/rfc/rfc8446#section-7.1)
is more than an HKDF invocation. Removing negotiation and certificates may
simplify the wire grammar but does not remove the need for transcript and
role binding. Verus is a good fit for parser bounds, state transitions,
nonce counters, replay bookkeeping and resource limits. It does not establish
cryptographic security from a successful provider return value. Prefer the
working reference until an independently reviewed alternative demonstrates
a concrete benefit such as smaller target builds or better Android support.

## Upgrade and release decision

For each pin change review source and ownership diffs, build scripts, enabled
features, transitive additions and relevant upstream disclosures. Repeat the
negative tests and stress matrix. Record compiler and native library versions,
OSV results, measurements, reviewer and rollback version. An empty advisory
scan cannot substitute for a maintainer or a source review. No production
owner or independent reviewer has yet been assigned. A missing security
contact, unmaintained dependency or unresolved issue should trigger isolation
or replacement review before exposure. Vendoring preserves a snapshot and
still requires an update owner.

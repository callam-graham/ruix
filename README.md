# ruix

[![ci](https://github.com/callam-graham/ruix/actions/workflows/ci.yml/badge.svg)](https://github.com/callam-graham/ruix/actions/workflows/ci.yml)
[![chain](https://github.com/callam-graham/ruix/actions/workflows/chain.yml/badge.svg)](https://github.com/callam-graham/ruix/actions/workflows/chain.yml)
[![docs](https://github.com/callam-graham/ruix/actions/workflows/docs.yml/badge.svg)](https://callam-graham.github.io/ruix/)

ruix is a declarative, reproducible Linux distribution and package manager
for servers and homelabs, after [GNU Guix](https://guix.gnu.org), written in
Rust with package and system definitions in Steel (a Scheme).

**[Read the manual](https://callam-graham.github.io/ruix/)** (source in
[`docs/manual`](docs/manual/src/SUMMARY.md)): getting started, concepts, a
cookbook, machines and services, writing packages, and the command
reference.

- **From source, reproducibly.** Everything is built from pinned source
  archives, starting at a few hundred bytes of hex0 machine code (following
  [live-bootstrap](https://github.com/fosslinux/live-bootstrap)) through GCC,
  the kernel, Rust and ruix itself, bit for bit reproducibly. CI publishes
  signed substitutes.
- **Declared machines.** An `operating-system` with Guix-style service
  types; atomic generations with roll-back; live switches and `ruix deploy`
  over SSH; a Rust PID 1 (`steelman`) that runs services as their own
  accounts in sandboxes.
- **Security first.** Post-quantum signatures and key exchange throughout
  (ML-DSA and ML-KEM hybrids), authenticated channels, secrets outside the
  store, CVE checks against NVD and OSV, and grafts that reach dependants.

ruix is young and x86_64 only. [The roadmap](docs/roadmap-after-phase7.md)
and [the plan](plan.md) record its phases; [design
decisions](docs/design-decisions.md) where it differs from Guix and NixOS.

## Ruix Connect

[Ruix Connect](crates/connect/README.md) explores remote access to individual
homelab services from native apps. It assumes in-person enrollment and key
distribution. The [Draft 1 review brief](docs/application-transport/crypto-review.md)
covers the experimental protocol and its open security questions.

## Writing packages

See [Writing packages](docs/manual/src/packages.md), or, for AI agents,
the self-contained [Guide for agents](docs/manual/src/agents.md).

## Developing ruix

On Linux with Rust, Bubblewrap at `/usr/bin/bwrap` and unprivileged user
namespaces:

```sh
cargo test --workspace
cargo run -p ruix-cli -- check-recipes
```

[AGENTS.md](AGENTS.md) is the project guidance for contributors and coding
agents.

## License

GNU General Public License version 3; see [LICENSE](LICENSE). The bundled Guix manual in
`docs/reference/guix` is under the GNU Free Documentation License.

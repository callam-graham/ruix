# ruix

[![ci](https://github.com/callam-graham/ruix/actions/workflows/ci.yml/badge.svg)](https://github.com/callam-graham/ruix/actions/workflows/ci.yml)
[![chain](https://github.com/callam-graham/ruix/actions/workflows/chain.yml/badge.svg)](https://github.com/callam-graham/ruix/actions/workflows/chain.yml)

ruix is an experimental declarative Linux distribution and package manager for
servers and homelabs. The [plan](plan.md) describes the phased implementation.
The current CLI evaluates a restricted Steel package language and builds its
explicit derivations in the local namespace sandbox.

See [the Phase 2 guide](docs/phase2.md) for the package format, seed import,
build commands, and the two-package example. [The contracts](docs/contracts.md)
describe the store, sandbox requirements, and its development limitations.

On Linux with Rust, Bubblewrap at `/usr/bin/bwrap`, and unprivileged namespaces,
run `RUIX_TEST_AMBIENT=secret cargo test --workspace` for the implementation
checks. Namespace tests fail if isolation cannot be created; they do not run
builders on the host as a fallback.

## Status

ruix is a research project, not yet usable as a distribution. Package and
system definitions are evaluated by Steel into a frozen IR; Rust owns the
store, sandboxed builder, generations, activation and a PID 1 supervisor. A
QEMU image boots two system generations and rolls back between them.

ruix builds from source starting at a few hundred bytes of hex0
([bootstrap plan](docs/phase7-bootstrap.md)), following
[live-bootstrap](https://github.com/fosslinux/live-bootstrap) through GCC,
the system packages, the kernel, Rust (through mrustc) and ruix itself,
with only pinned source archives as inputs. The build is bit-for-bit
reproducible, and the `chain` workflow publishes signed substitutes from
GitHub's runners. On top of that, ruix has authenticated channels, per-user
profiles, `ruix shell` and `ruix pack`, live system switches and `ruix
deploy`, a shared-store daemon, grafts, and CVE checks for Rust crates
(the roadmap's Phases 8–12, `docs/roadmap-after-phase7.md`).

[The comparison with Guix](docs/guix-comparison.md) (Phase 13) lists what
ruix still lacks, ranked; security and real-machine gaps come first.

## License

GNU General Public License version 3; see [LICENSE](LICENSE). The bundled Guix manual in
`docs/reference/guix` is under the GNU Free Documentation License.

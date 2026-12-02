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

The current work is Phase 7, a Guix-style source bootstrap
([plan](docs/phase7-bootstrap.md)): following
[live-bootstrap](https://github.com/fosslinux/live-bootstrap), ruix builds
from a few hundred bytes of hex0 to GCC 13, the build tools, the kernel and
the system packages, with only pinned source archives as inputs, and the
build is bit-for-bit reproducible across stores. The bootable system has
been built this way; Perl, Python and CMake follow, and Rust (through
mrustc) is in progress. The `chain` workflow repeats the from-hex0 build on
GitHub's runners and checks it against the hashes recorded in
`docs/phase7-records/`.

## License

GNU General Public License version 3; see [LICENSE](LICENSE). The bundled Guix manual in
`docs/reference/guix` is under the GNU Free Documentation License.

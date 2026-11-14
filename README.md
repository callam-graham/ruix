# ruix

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

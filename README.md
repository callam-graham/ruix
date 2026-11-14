# ruix

ruix is an experimental declarative Linux distribution and package manager for
servers. The [plan](plan.md) describes the phased implementation; the
[contracts](docs/contracts.md) document the current local store and sandbox API.
The CLI is not implemented yet.

For the Phase 1 demonstration on Linux, install Bubblewrap at `/usr/bin/bwrap`
and a Rust toolchain that can build a static x86-64 GNU fixture, and permit
unprivileged namespaces. Run `RUIX_TEST_AMBIENT=secret cargo test --workspace`.
The test fails if the required sandbox cannot be created; it does not fall back
to running builders on the host. See [test seed provenance](docs/test-seed.md).

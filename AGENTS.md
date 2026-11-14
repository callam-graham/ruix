# ruix project guidance

ruix aims to be a declarative, reproducible Linux distribution and package
manager for servers and homelabs. Read [the plan](plan.md) and the pinned
[Guix manual](docs/reference/guix/README.md); Guix is the architectural
reference, but drop-in compatibility is not required.

Steel evaluates package and service definitions into versioned static IR; Rust
owns the store, builder, activation, and supervisor. Derivations declare their
builders and inputs. Generations retain built system configurations for atomic
profile selection and reboot-based rollback. Service composition is distinct
from the runtime service dependency graph; the Rust PID 1 supervisor does not
run Steel. Bootstrap begins with a recorded Buildroot and Rust seed and aims
later at self-hosting and a reduced binary trust root.

The workspace has `common`, `store`, `builder`, `evaluator`, `activator`,
`supervisor`, and `cli` crates. `scheme/` holds future Steel definitions;
`tests/` holds integration fixtures. The [initial contracts](docs/contracts.md)
and [test seed](docs/test-seed.md) describe Phase 1's starting point, not
implemented functionality.

Current phase: Phase 1 is next; Phase 0 is complete. Follow the phase gates and
update the plan's progress record and this file as scope or commands change.
Validate the scaffold with `cargo metadata --no-deps` and
`cargo check --workspace`; use focused behavior and failure tests for subsequent
implementation. Namespace demonstrations require a Linux host that permits the
necessary unprivileged namespaces; report unavailable capabilities explicitly.

# Phase 2: Steel packages

`ruix` embeds Steel 0.8.3. Each `.scm` package file is a self-contained module
with one top-level `(module ...)` expression. The constructors in
`scheme/core/records.scm` provide runtime field contracts; Rust validates the
result, resolves named dependencies, detects cycles, and emits BuildPlan IR v1.
`origin` currently denotes an explicitly imported single-file seed and its
SHA-256. Fetching URL origins and general-purpose toolchains belong to Phase 3.

The supported module language consists solely of string literals and calls to
`module`, `origin`, `package`, `derivation`, `seed-input`, `package-input`,
`environment`, `ordinary-output`, `fixed-output`, `root`, `text-file`,
`copy-file`, `unpack-source`, `assemble-rust-sysroot`,
`derivation-with-mounts`, `runtime-mount`, `network-derivation`, `fetch-source`,
`phase-derivation`, `build-phase`, and `list`. Bare identifiers, imports, macros, mutation, arbitrary
functions, and other Scheme forms are rejected before Steel evaluates the file.
This deliberately narrow language prevents definitions from observing the
clock, environment, filesystem, network, or random state; Steel's own sandbox
alone does not remove all stateful primitives. It also means package files do
not yet import each other. A module must contain at least one root and every
package must be reachable from a root. Duplicate names, missing origins,
missing packages or outputs, cycles, and invalid IR fields are errors.
Definitions are validated before opening the store or executing a builder.

See [example.scm](../tests/fixtures/recipes/example.scm) for a two-package graph. The
`text-file` and `copy-file` helpers are ordinary derivations which explicitly use
the Phase 1 test fixture's `write-out` and `copy-in` commands; they are not yet
general-purpose package build helpers. A lower-level declaration has the form:

```scheme
(package "name" "x86_64-unknown-linux-gnu"
  (derivation "builder-input-label" "self"
    (list "argument")
    (list (environment "KEY" "value"))
    (list (seed-input "builder-input-label" "origin-name")
          (package-input "dependency-label" "other-package" "out"))
    (list (ordinary-output "out"))))
```

`fixed-output` takes a name and a lowercase SHA-256 of its file bytes. See
[the IR contract](contracts.md) for sandbox environment variables and the
restrictions on names and builder paths.

To run the example on the documented x86-64 GNU development toolchain:

```sh
rustc --edition=2024 -C target-feature=+crt-static -C opt-level=2 -C strip=symbols tests/fixtures/seed.rs -o /tmp/ruix-seed
sha256sum /tmp/ruix-seed
cargo run -p ruix-cli -- import-seed /tmp/ruix-seed 13e0f89438b25f503eb01e9eb60f4582417a7152d0c12b83643162bb6d5a48ef fixture --store /tmp/ruix-demo
cargo run -p ruix-cli -- eval tests/fixtures/recipes/example.scm
cargo run -p ruix-cli -- build tests/fixtures/recipes/example.scm --store /tmp/ruix-demo
cargo run -p ruix-cli -- check-repo
```

Import verifies the supplied hash; use the recorded hash only when the built
artifact matches it. A different development fixture requires a new recorded
hash and a matching origin definition. See [test-seed.md](test-seed.md) for
provenance. By default, seed import and build use a `.ruix` backing directory in the current
working directory; `--store` selects another backing directory. This choice does
not change the logical paths seen by builders. The `build` command prints logical store paths; the temporary
backing objects are under the store's `store/` directory. `--bwrap` selects an
absolute path to Bubblewrap when it is not `/usr/bin/bwrap`.

`check-repo` recursively finds and evaluates every `.scm` file under
`scheme/packages` and `scheme/services`, in sorted order, without opening a
store or building. `--scheme DIR` selects another tree. Service-specific
contracts and service composition remain Phase 4 work; no service modules are
present yet. Module trees containing symlinks are rejected. `eval` prints the
canonical JSON BuildPlan, and repeated evaluation of a supported module has the
same bytes regardless of the caller's environment. Neither command imports seed
artifacts or fetches sources.

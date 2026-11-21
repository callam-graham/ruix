# Phase 3 package recipe migration status

Phase 3 package-specific build helpers are still experimental Rust executables
in `crates/source/src/bin/`. Their companion `.scm` files are currently under
`bootstrap/examples/`; `scheme/packages/` does not yet contain the core package
recipes. The helper executables remain usable by the bootstrap scripts.

The Phase 2 declaration language can produce only a fixed set of constructors
containing literal strings and lists. The current IR describes one builder
invocation, its literal arguments and environment, declared inputs, outputs,
and runtime mounts. It has no representation for an ordered phase list,
input-relative path interpolation, configure options as structured fields,
or selecting/installing named files from a build tree. Those gaps are directly
relevant to the Linux, musl, BusyBox, zlib, OpenSSH, and Cargo/uutils helpers.
Embedding those policies in opaque argument strings or adding special
constructors for each package would either make the IR ambiguous or repeat the
package-specific Rust implementation in Steel.

Accordingly, the package-specific helpers are deprecated as the long-term
package interface, but are retained for the existing bootstrap demonstrations.
No package helper has been migrated by this status note. A follow-up migration
must first define a generic, deterministic `run-phases` builder contract that
can express command sequencing, declared tool lookup, working directories,
and output installation using the existing IR fields. If this cannot be done
without extending the IR or restricted Steel language, document the limitation
and defer rather than adding package-specific escape hatches. Generic archive
unpacking, Cargo invocation, and profile assembly remain valid reusable
builder responsibilities.

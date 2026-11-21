# Phase 3 package recipe migration status

Steel declarations exist for musl 1.2.5, BusyBox 1.37.0, and uutils/coreutils
0.12.0 echo. Musl and BusyBox evaluate as deterministic IR v4. The uutils echo recipe now uses generated Cargo configuration with an input-relative vendor path, but still fails Steel evaluation with an arity error. `ruix check-recipes`
validates recipes without executing derivations.

The Rust helpers remain operational for bootstrap scripts. Generic phase
execution and helper-equivalence builds have not been demonstrated.

## Remaining expression and verification gaps

IR v4 represents phase working directories, literal generated files, derived
environment values, pinned tree origins, mkdir/copy-tree/symlink staging,
declared-binary applet enumeration, guarded exactly-one source replacement, and
output file selection. Tree seed import remains unimplemented.

- **musl:** the plan records ordered applet/source staging, configure,
  `make -j1`, install invocations, environment, working directory, and `lib`
  plus `usr/lib` selection (including the loader under `lib`). Execution
  equivalence cannot be checked without bwrap. Generic phases are metadata and
  do not execute these invocations yet.
- **BusyBox:** staging and the guarded Makefile rewrite are represented. There
  is no generic operation to copy the pinned config file to `/tmp/build/.config`
  and make it writable. The requested output selection is `bin/busybox`.
- **uutils echo:** evaluation must be repaired. A literal generated file cannot
  embed the resolved vendor store path required in Cargo `config.toml`; derived
  environment values cannot interpolate file contents. The helper copies the
  resulting Cargo binary to its output path; selection can be described, but
  generic phase execution remains future work.

Plan-shape fixtures and uutils arity diagnosis remain. Isolated helper-equivalence builds remain unavailable without bwrap. No derivations were run.

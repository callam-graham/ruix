# Phase 3 package recipe migration status

Steel recipes now exist in `scheme/packages/` for musl 1.2.5, BusyBox 1.37.0,
and uutils/coreutils 0.12.0 echo. They evaluate as deterministic IR v4 plans and
use ordered phases, declared inputs, structured musl configure options, and
output file selections. Run `ruix check-recipes` to evaluate and validate every
package recipe without executing derivations.

These are migration drafts, not yet replacements for the successful bootstrap
helpers. The current phase IR cannot express all helper behavior, so the drafts
do not claim matching executable derivations or output bytes. Helpers remain
retained for bootstrap scripts until the relevant gates are re-run.

## Exact remaining expression gaps

- **musl:** `ruix-musl-build` enumerates the declared BusyBox binary's applets,
  creates `/tmp/tools` symlinks, copies the source tree to `/tmp/source`, makes
  it writable, runs configure and make from `/tmp/build`, and sets a derived
  PATH, compiler variables, and runtime library path. The recipe IR has no
  directory creation, applet enumeration, symlink, copy/chmod, working-directory,
  or output-tree-root operation. Its current phase declarations are descriptive
  and do not reproduce those steps.
- **BusyBox:** in addition to the source staging and tool setup above,
  `ruix-busybox-build` links declared bzip2 as an applet, copies the config to
  `/tmp/build/.config`, chmods it, rewrites exactly one `/bin/pwd` token in the
  source Makefile (and fails unless there is exactly one), invokes `make -C`
  with `O=/tmp/build`, `ARCH=x86_64`, `CROSS_COMPILE`, and `HOSTCC`, then copies
  the built binary to the output. Steel currently cannot express the guarded
  source rewrite, working directory, or output copy. `install-files` selects
  paths from an existing build tree, but cannot perform this preparation.
- **uutils echo:** `ruix-cargo-uutils` generates Cargo's source replacement
  config using the vendor input path, sets `RUSTC`, `RUSTC_WRAPPER`,
  `RUIX_RUST_SYSROOT`, `RUIX_GNU_LINK_DIR`, derived `LD_LIBRARY_PATH`, and the
  encoded Rust flags, uses a fixed Cargo target directory and HOME/PATH, then
  copies `coreutils` from the target release directory to the output. The IR
  cannot generate config files, derive environment values from input roots,
  set a phase working directory/target directory with isolation semantics, or
  copy that artifact. The recipe's literal phase metadata therefore does not
  reproduce the helper invocation.

The current evaluator also treats seed origins as individual seed files, while
the bootstrap helpers consume directories and package trees assembled by
separate derivations. Recipes must not be built until those inputs and all listed
operations are represented faithfully. Do not weaken determinism or introduce
package-specific constructors to close these gaps; retain the helpers until a
generic contract can express the operations and the builds can be revalidated.

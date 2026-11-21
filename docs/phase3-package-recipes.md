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

Addressed generically in IR v4: (1) phase working directories, (2) literal
generated-file emission, (3) derived environment values from declared input
paths, and (4) hash-pinned directory-tree seed inputs. These contracts are
represented and validated, but the builder/store does not yet execute phase
operations or import tree seeds.

- **musl:** `ruix-musl-build` enumerates the declared BusyBox binary's applets,
  creates `/tmp/tools` symlinks, copies the source tree to `/tmp/source`, makes
  it writable, runs configure and make from `/tmp/build`, and sets a derived
  PATH, compiler variables, and runtime library path. Remaining gaps include directory creation, applet enumeration, symlink,
  copy/chmod, and output-tree-root operations. Its current phase declarations are descriptive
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
  copies `coreutils` from the target release directory to the output. The IR can now generate literal config files, derive environment values from
  input roots, and set a phase working directory with isolation semantics. It
  still cannot perform staging copy/chmod operations or copy that artifact. The recipe's literal phase metadata therefore does not
  reproduce the helper invocation.

Open work remains for musl applet enumeration, guarded source rewrite, staging
copy/chmod operations, directory creation, symlinks, and output-tree copying.
Do not weaken determinism or introduce package-specific constructors; retain
the helpers until remaining operations are represented faithfully and builds
can be revalidated.

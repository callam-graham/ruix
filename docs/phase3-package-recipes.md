# Phase 3 package recipe migration status

Steel recipes for musl 1.2.5, BusyBox 1.37.0, and uutils/coreutils 0.12.0 echo
evaluate as IR v4. `ruix check-recipes` validates them without executing
derivations. Their canonical output is checked under changed host environment
variables by the CLI fixture. Evaluator plan-shape fixtures compare phase order,
argv, environment keys, working directories, staging operations, generated
files, output selection, and declared outputs with the deprecated Rust helper
invocations.

Resolved migration gaps include root references in generated files and working
directories, the documented `copy-file` constructor name, the `RUIX_*` policy
from [phase3-language.md](phase3-language.md), BusyBox config copy with mode,
and the package/helper pin refresh recorded in [plan.md](../plan.md).

## Remaining gaps

- Phase records and their staging operations are declarative metadata. The Rust
  builder does not yet execute arbitrary phase argv/env invocations, so matching
  plan shape does not demonstrate helper-equivalent builds.
- The helper launchers invoke `/bin/sh`, `/tmp/tools/*`, and absolute `/tmp`
  paths. These are retained in recipe argv and staging paths to describe current
  helper behavior. A portable execution model that lowers these paths to the
  builder's isolated build tree has not been established.
- The musl helper passes configure options as individual argv values, while IR
  retains them as `configure_options` metadata; the fixture checks both the
  configure command and those ordered options. Configure options are not yet
  expanded into executable argv by the builder.
- BusyBox helper explicitly runs `chmod -R u+w` after copying the source tree.
  The current `copy-tree ... writable` operation represents the resulting
  writable tree but does not encode that exact recursive chmod command.

No derivations were run. The bwrap-dependent CLI test remains excluded because
`/usr/bin/bwrap` is unavailable in this environment.

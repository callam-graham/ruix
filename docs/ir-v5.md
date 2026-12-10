# IR v5 (frozen 2026-11-27)

IR v5 is the build-plan contract for the Phase 7 source bootstrap. It is
**frozen**: the meaning of every field below, and the bytes that feed
derivation identity, will not change. Any later change gets a new IR version
and a new identity domain tag, and v5 plans keep evaluating and hashing as
they do today. This matters because Phase 7 chains take hours to days to
rebuild, and every identity change rebuilds everything downstream of it.

v5 is a strict superset of v1–v4. A v1–v4 plan is still valid and hashes as
before; v5 adds two features and the plan's `ir_version` is 5 when it uses
either.

## What v5 adds

### Plan `sources` (metadata, not identity)

```json
"sources": {
  "stage0-posix-1.9.1.tar.gz": {
    "sha256": "f4fdda67…",
    "urls": ["https://github.com/oriansj/stage0-posix/releases/download/Release_1.9.1/stage0-posix-1.9.1.tar.gz"],
    "content": "source"
  }
}
```

- Keys are seed names. Each entry must match a `Seed`/`SeedTree` input of the
  plan with the same SHA-256, and only seeds used by the plan's derivations
  are listed.
- `urls` are tried in order; `http://` and `https://` only.
- `content` is `source` (an upstream source archive) or `binary` (prebuilt
  bytes). It is recorded in the store's seed origins and reported by
  `ruix seeds`, so Phase 7 gates can tell source pins from binary seeds.
- Seed store paths depend only on name and SHA-256, so sources are **not**
  part of derivation identity: mirrors can be added or replaced without
  rebuilding.
- `ruix build` fetches each missing seed itself (verifying the SHA-256 before
  registering anything) and records a `fetched` origin with the URL that
  served it. Build sandboxes never get network access for this.
- When every URL fails, **source mirrors** are tried (Phase 14): URL
  templates with `{sha256}` and `{prefix}` (its first hex digit), from
  `ruix build --source-mirrors` or `source-mirror` lines in a substitutes
  file. `chain.yml` mirrors every file seed to the releases
  `sources-<prefix>` (asset `<sha256>`). The bytes must still match.
- **Git sources** (Phase 14, an optional field, so other plans are
  unchanged): `"git": {"url": "https://…", "commit": "<full ID>"}` with
  no `urls` and `content` `source`. The seed must be a `SeedTree` input;
  its SHA-256 is the `ruix-tree-v1` content hash of the commit's tree as
  `git archive` exports it (read-only, no `.git`). The orchestrator
  fetches it with the host's `git` and unpacks the archive in the build
  sandbox. Recipes declare it with
  `(git-source name tree-sha256 url commit)` and use it as a seed input,
  a directory.
- Archives are unpacked by `ruix unpack-source` inside a Bubblewrap
  sandbox (no network; only the archive, the output directory and the
  `ruix` executable's own files), when Bubblewrap works on the host;
  otherwise in-process, with a warning.

### Orchestrator built-ins

A derivation whose `builder.input` is `"builtin"` is executed by the ruix
binary itself, not by an executable in a sandbox. The label `builtin` is
reserved and may not name an input. Built-in derivations use the identity
domain `ruix-derivation-v5`.

Only one built-in exists:

| `builder.path` | `args` | inputs | outputs |
|---|---|---|---|
| `unpack` | `["tar"]`, `["tar.gz"]` or `["tar.xz"]` | exactly `source` (a file seed or a file derivation output) | exactly ordinary `out` |

`unpack` extracts the archive with the same hardened extractor used by
`ruix unpack-source` (no entries escaping the tree, links resolved after all
files are written, size and entry caps). Built-ins take no environment,
mounts, phases or network. They exist so the bootstrap does not depend on a
separately built unpacker seed: the orchestrator is already in the trust
base (plan.md Phase 7, review R5).

## The v5 recipe language

The evaluator front end changed with v5; the IR it produces is the same for
equivalent declarations, whatever helper functions produced them.

- Files are **libraries** (imports and definitions only) or **entry modules**
  (imports, definitions, then one final `(module ...)` or `(system ...)`).
- `(import "relative/path.scm")` forms come first. Paths are relative to the
  importing file. Each library is evaluated once, in dependency order; cycles
  are errors, and a name may be defined only once across all loaded files.
- Allowed forms: `define` (values and functions, including rest parameters),
  `lambda`, `let`/named `let`, `let*`, `letrec`, `if`, `cond`/`else`, `when`,
  `unless`, `and`, `or`, `begin`, string/number/boolean literals.
- Every identifier must resolve to a local binding, a definition in a loaded
  file, a core constructor (`scheme/core/records.scm`), or the pure prelude
  (`ruix_evaluator::PRELUDE`: list, string and arithmetic primitives). This is
  checked statically before evaluation, so Steel primitives with effects
  (`open-input-file`, `eval`, clocks, ...) are unreachable even though the
  sandboxed engine defines them. `set!`, `quote`, macros and `require` are
  rejected.
- New constructors: `(source name sha256 url-or-urls content)`,
  `(unpack name system source format)`, `(builtin-derivation ...)`, and
  `(declarations ...)`, which splices a group of declarations into a module.
  Groups flatten, identical repeated declarations merge, and conflicting ones
  are errors.
- `(include-text name "relative/path")` (added 2026-11-28, front end only)
  is a top-level definition that binds `name` to the UTF-8 text of a file
  next to the recipe, read by the loader before evaluation (at most 1 MiB,
  a regular file, path relative to the including file). Build scripts and
  patches live as ordinary files (`scheme/lib/kaem/`, `scheme/lib/bash/`)
  and enter a derivation only where a recipe embeds the text, for example
  in a `generated-file`; editing the file then changes that derivation's
  identity like any other content. The IR is unchanged.
- Every package a module declares is lowered and validated, but the plan
  keeps only the closure of its roots, so a module can import a whole chain
  library and root part of it.

## Repository layout and lint

- `scheme/lib/`: libraries. `scheme/chains/`: whole-chain entry points, for
  example `ruix build scheme/chains/stage0.scm`.
- `ruix check-recipes` checks every library and entry module (`lib/`,
  `chains/` and any `packages/`). None may contain literal `/ruix/store/`
  paths or raw `derivation-input` IDs; packages are referenced by name. The
  Phase 3–6 recipes that embedded Buildroot-era store paths were retired in
  Phase 7 R1.

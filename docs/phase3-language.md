# Phase 3 recipe language: ordered build phases

`phase-derivation` adds an ordered list of `build-phase` records to a package.
Each record takes a name, literal argv list, environment list (using
`environment` records), and lists of declared input and output labels:

```scheme
(phase-derivation "tool" "self"
  (list (seed-input "tool" "tool")) (list (ordinary-output "out"))
  (list (build-phase "configure" (list "./configure") (list)
                     (list "tool") (list "out"))))
```

Phase order is preserved. Each argv and environment value is literal and the
phase's labels must name derivation inputs and outputs. Empty phase lists,
unknown labels, and non-literal or stateful expressions are rejected. Evaluation
uses no host environment, filesystem, clock, network, or random state.

Plans containing phases use IR v4. The ordered `phases` array is included in
canonical JSON and derivation identity; maps use the existing canonical key
ordering, so identical declarations produce identical bytes and hashes.
The Rust builder runs declared build-tree operations before the declared builder
invocation. General command phase execution remains future work.

Phase argv may contain `(input-path "label" "component" ...)`. This pure
constructor composes literal relative path components into a stable
`@input:label/path` reference. The input label must be declared, and components
must be safe relative paths. It performs no lookup on the host. A phase may
also contain `(install-files "output" (list "tree/source")
(list "destination"))`; source and destination lists are literal, nonempty,
equal length, safe relative paths. Output labels must be declared, and
destinations for one output may not overlap. IR v4 adds optional
`input_paths` and `installs` phase fields, omitted when empty, so existing v4
canonical serialization remains unchanged. Missing source files can only be
detected when a future builder executes installation against the build tree.

Follow-up constructs:

- Structured configure options are represented as typed phase fields (see below).

Phases may declare structured configure options after their install selection:

```scheme
(build-phase "configure" (list "./configure") (list) (list "source" "tool") (list "out")
  (list)
  (configure-options
    (configure-flag "--disable-nls")
    (configure-value "--prefix" (input-path "tool" "usr" "local"))))
```

`configure-options` contains ordered `configure-flag` and `configure-value`
records. Values retain a key and value as separate fields; an input-relative
path value uses the same pure `input-path` constructor as phase argv. The
referenced input must be declared by the derivation. All fields remain literal
and stateful or arbitrary expressions are rejected. IR v4 adds the optional
`configure_options` phase field, omitted when empty, preserving existing v4
canonical bytes and identities. Configure options remain declarative metadata.

Generic IR v4 phase extensions also support working directories, literal
generated files, derived environment values, and hash-pinned directory inputs.
Use `(working-directory "@input:source/subdir")` for a declared input tree or
`(working-directory "@build/subdir")` for the build tree. These paths are
relative to the isolated build environment; absolute paths, `.`/`..` components,
and escapes are rejected.

`(generated-file "relative/path" "literal contents")` writes fixed text into
the build tree at that phase. `(derived-environment "KEY" "format {}"
(list (input-reference "tool" "usr" "lib")))` formats declared input-relative
paths into an environment value; each `{}` consumes one path in order, or
`{N}` selects path `N`. The two forms cannot be mixed, the placeholders must
not outnumber the paths, and every declared path must be used; evaluation and
the builder both reject a mismatch. Other braces (for example `${HOME}`) are
literal. Neither construct reads host state. Input labels and paths are
validated during evaluation.

`(origin-tree "name" "sha256")` declares a directory-tree seed with a required
lowercase 64-character SHA-256. `seed-input` may refer to a file or tree origin.
The IR adds optional fields, omitted when empty, preserving existing v4
canonical bytes. Store import and execution of tree seeds remain unimplemented.

The final optional `build-phase` field declares ordered build-tree operations:

```scheme
(mkdir "tools")
(copy-tree "source" "musl-1.2.5" "source" "writable")
(symlink "../source" "tools/src")
(applet-symlinks "busybox" "tools")
(replace-one "source" "source/Makefile" "/bin/pwd" "pwd")
```

Operation paths are safe relative paths and referenced input labels must be
declared. Copy mode is `writable` or `preserve`. Applet enumeration runs the
declared binary with `--list` inside a bubblewrap sandbox that contains only
that binary and the derivation's runtime mounts (no network, cleared
environment), and creates one symlink per returned applet; the binary never
runs on the host.
`replace-one` fails unless its literal token occurs exactly once. Operations
are executed in order in the temporary build tree mounted as `/tmp`; their
ordered data contributes to canonical IR v4 and derivation identity.


Staging also supports `(declared-file-copy "config" "busybox.config"
"build/.config" "0644")` to copy one file from a declared input into the build tree, optionally setting a Unix mode. Generated files may use `generated-file-compose` with ordered `content-literal` and `input-reference` parts; paths are resolved only from declared input labels, without host lookups. `declared-file-copy` accepts an optional octal mode string such as `0644`; the mode is interpreted in base eight and retained in canonical IR. Empty optional fields are omitted from canonical IR v4.

## Phase isolation and host-side file access (2026-11-27)

- Each phase sees only the inputs it lists. Its declared inputs are bound
  read-only at their logical paths; other derivation inputs are absent.
  Runtime mounts are bound for every phase. Recipes therefore list every input
  a phase uses, including inputs reached through symlinks staged into the
  build tree by an earlier phase (GCC's in-tree `gmp`/`mpfr`/`mpc`) and
  absolute paths recorded by an earlier phase (configure results).
- Each phase may write only the outputs it lists; the derivation's other
  outputs are bound read-only. `install-files` may target only the phase's
  declared outputs. `/ruix/store` is otherwise a private directory, so stray
  writes there are discarded.
- Phase sandboxes set the hostname `ruix-build`, unshare the cgroup namespace
  where supported, and set `RUIX_INPUT_<hex>` for the phase's inputs and
  `RUIX_OUTPUT_<hex>` for every output, as for single-command derivations.
- `@input:<label>`, `@output:<label>` and `@build` placeholders match only a
  complete label: `@input:sdk` never rewrites the prefix of `@input:sdk2`.
- The host-side engine never follows a symlink inside the build tree or an
  output directory. Phase logs, generated files, staging operations, guarded
  rewrites, failure diagnostics and installs walk paths one component at a time
  with `O_NOFOLLOW`. An install source that is itself a symlink is resolved in
  the sandbox view (`/tmp/...` or relative, never leaving the build tree);
  symlinks nested inside an installed directory are copied as symlinks.
- Before a build runs, the builder executable is resolved through its declared
  input (never the host filesystem) and audited: a dynamically linked builder
  needs its interpreter and libraries in the declared view, and a `#!` builder
  needs its interpreter there. Phase derivations also audit their ELF file
  inputs. `$ORIGIN` in RPATH/RUNPATH resolves from the file's logical store
  location, absolute `DT_NEEDED` names resolve inside the view, `..` may not
  climb above the view root, and `$LIB`/`$PLATFORM` are rejected.

## Root references and reserved environment names (2026-11-21)

Three determinism-preserving clarifications landed while aligning the core
recipes with the bootstrap helpers:

- An `input-reference` (in generated-file content parts and derived
  environment values) and a `working-directory` may now name an input or build
  root with no path components: `(input-reference "vendor")` and
  `(working-directory "@build")` are valid and canonicalize deterministically.
  Any provided components must still be safe relative paths. This matches the
  existing `phase.input_paths` rule.
- Phase environment variables and derived environment keys may use `RUIX_*`
  names except the runner-reserved `RUIX_INPUT_*`, `RUIX_OUTPUT_*`, and exact
  `RUIX_BUILD_PLATFORM`; builders may legitimately consume their own
  `RUIX_*` configuration (for example `RUIX_RUST_SYSROOT`), and the derivation
  contract is unchanged because values remain explicit, hashed IR fields.
- The top-level Steel form `copy-file` is the recorded Phase 2 name
  (`docs/phase2.md`); an undocumented rename to `stage-file` was reverted, and
  the graph-level rejection fixtures (`missing package`, `cycle`) were
  restored to their original intent.

## Single-module system declarations (Phase 4)

`ruix system build <module.scm>` accepts one literal `(system ...)` expression.
The `system` constructor takes a name, package definition list, account list,
static-file list, activation list, and service list. `account` takes name,
numeric literal uid/gid, home, and shell; `static-file` takes an absolute path
and literal content; `activate` takes a name, argv, and package output reference
lists (`"package:output"`); `service` takes a name, executable reference,
argv, environment key/value pairs, and dependency names. Executables use the
same `package:output` reference syntax. Package references must identify
package declarations in that system expression. This is a single-module
lowering into provisional `SystemManifest` IR; it does not execute packages or
activate the generated generation. The package list may also contain the
`origin`/`origin-tree` declarations its packages use: each package is lowered
and validated exactly like a package module, its outputs are its declared
outputs, and its provenance entry is `derivation:<derivation id>`. Definitions are literal constructor data;
unknown shapes, host/stateful expressions, duplicate identities, missing
references, and service dependency cycles fail evaluation.

## Ordered system composition

`ruix system build <module.scm>...` accepts one or more literal `(system ...)` expressions in the order listed on the command line. A single module retains the same behavior. The system name must match across modules.

Composition uses one deterministic merge rule: entities are keyed by their declared name (static files by absolute path). A repeated entity is accepted only when the complete lowered entity is identical; identical duplicates are idempotent, while changed or partial duplicates are rejected with the entity kind and key. This rejects changed account, file, action, service, and package definitions rather than combining their fields. Distinct entities accumulate in module order; keyed collections serialize in stable name/path order, and activation actions retain first-seen order. Package declarations are compared as complete literal constructor records. Runtime service `requires` names are unchanged during composition; missing references and cycles are checked against the merged service set, independently of module composition order.

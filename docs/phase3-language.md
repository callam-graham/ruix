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
Execution of phase lists is a later builder change; current execution remains
the existing builder invocation.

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
canonical bytes and identities. The Rust builder does not yet execute phase
lists or interpret these options.

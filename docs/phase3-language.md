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

Follow-up constructs:

- Path interpolation will refer to declared input paths without ambient lookup.
- Structured configure options will represent flags and values as typed fields.
- File selection will install explicitly named files from build trees.

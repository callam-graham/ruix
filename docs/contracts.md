# Initial build contracts (IR version 1)

This is a design contract, not an implemented API. It covers Phase 1; the
Steel transport will be chosen in Phase 2. The [Guix manual's derivation and
store sections](reference/guix/README.md#relevant-sections) are the design
reference. ruix does not promise Guix's wire format, hash algorithm, or store
compatibility.

## Values and encoding

A BuildPlan is a JSON object with exactly `ir_version` (integer `1`),
`derivations` (array), and `roots` (array of output references). A derivation
has exactly `name`, `system`, `builder`, `args`, `env`, `inputs`, and `outputs`.
Unknown fields, duplicate JSON object keys, invalid UTF-8, non-integer numbers,
and unsupported versions are errors. Strings must be Unicode scalar values;
paths and names have the additional restrictions below. No implicit defaults are
part of the identity. Implementations must reject malformed objects before any
builder runs.

Canonical bytes use RFC 8785 JSON Canonicalization Scheme (UTF-8, no whitespace,
its string escaping and UTF-16 object-key ordering). The version 1 schema uses
no floating-point values. Arrays retain order; for unordered collections,
validation requires the order specified below. This avoids reliance on source
file formatting or map iteration order. Hashes are SHA-256 over the stated
UTF-8 domain prefix followed by canonical bytes; hexadecimal is lowercase and
has 64 characters. Paths use RFC 4648 lowercase base32 without padding for the
full 32-byte digest (52 characters), not Nix/Guix base32.

## Derivations and references

`name` is 1–80 ASCII letters, digits, `+`, `-`, `_`, or `.`, and must start
with an ASCII letter or digit. `system` is a nonempty ASCII platform identifier
such as `x86_64-unknown-linux-gnu`. `builder` is an input file reference:
`{"input":"LABEL","path":"bin/builder"}`. `args` is an ordered array of
strings; `env` is an object of explicit string values with nonempty POSIX-style
variable names (`[A-Za-z_][A-Za-z0-9_]*`). No host environment is inherited.
Builder-relative paths use slash-separated, nonempty components, excluding `.`
and `..`; absolute paths and NUL are forbidden. Arguments and environment
values may refer to deterministic store paths calculated from input references.
The builder executable and all of its runtime dependencies must be in declared
inputs. The Phase 1 engine adds only its documented deterministic variables;
collisions with engine-reserved variables are errors.

`inputs` is an object from labels matching the name rule to either
`{"kind":"seed","sha256":"HEX","name":"NAME"}` or
`{"kind":"derivation","id":"HEX","output":"NAME"}`. A seed digest
identifies its imported, verified artifact bytes; Phase 1 seeds are single files.
A derivation ID identifies another derivation in the plan, and `output` names
one of its declared outputs. Each builder input label must exist. Paths supplied
by inputs are mounted read-only at their logical store paths. Duplicate logical
paths must represent the same object. An input reference never embeds the
referenced derivation itself.

`outputs` is a nonempty object keyed by output name (same name rule), whose
value is either `{"kind":"ordinary"}` or
`{"kind":"fixed","sha256":"HEX"}`. Phase 1 fixed outputs are single files
whose bytes must match the digest; directory hashing and network-enabled fetches
are deferred. Ordinary outputs can be files or directories; Phase 1 must define
and document a deterministic content-tree encoding before recording their
actual hashes. Actual content hashes and discovered store references are
metadata and do not affect derivation identity.

The derivation ID is SHA-256 of `ruix-derivation-v1\n` followed by the canonical
JSON encoding of the derivation object. A plan contains each derivation once,
sorted by ID as lowercase hex; each root is `{"id":"HEX","output":"NAME"}`
and roots are sorted by `(id, output)` with no duplicates. IDs are computed
from the leaves upward; missing inputs, mismatched IDs when resolving a
reference, duplicate IDs, cycles, and unknown outputs are errors. A derivation's
ID includes the platform, declared inputs, builder, environment, arguments,
named outputs and fixed-output expectations. Different declaration inputs may
produce identical bytes without having the same identity.

## Store paths and plan validation

The logical store is `/ruix/store`, independent of the host directory backing a
temporary store. A StorePath has exactly `/ruix/store/<hash>-<name>` with no
additional components. For an output, `hash` is lowercase base32 of SHA-256 of
`ruix-output-v1\n` followed by canonical JSON of
`{"id":"HEX","output":"NAME"}`; the path name is `<derivation-name>-<output>`.
The combined name must satisfy the name grammar and fit 161 bytes. A seed path
uses SHA-256 of `ruix-seed-v1\n` followed by canonical JSON of the seed reference,
then `-<seed-name>`. These paths are input-addressed, not hashes of output
contents. Using the derivation ID rather than output bytes prevents a circular
identity. A builder sees the same logical paths regardless of host backing path;
the sandbox must mount them there, or fail rather than substitute host paths.

The full plan is validated before execution: schema, names, references, platform,
cycles, root reachability, canonical order, and seed availability/verification.
Unused derivations are rejected. Errors should identify the derivation, field,
and offending reference without discarding the underlying IO or sandbox error.
Build failures never register successful outputs. Phase 1 must specify and test
locking, staging, interrupted builds, publication and registration recovery
before claiming its gate. The current contract does not claim implementation of
those behaviors.

## Later IR

`SystemManifest` will describe a complete static system generation, including
its runtime services and activation inputs. `ServiceSpec` will describe a
lowered runtime service and its dependency and process supervision requirements.
Their complete fields and versions remain provisional until Phase 4; Steel's
composition graph is distinct from the supervisor's runtime graph.

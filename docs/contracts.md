# Initial build contracts (IR version 1)

This is the versioned Phase 1 contract; the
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
`{"input":"LABEL","path":"bin/builder"}`. When the input is a single-file
seed, the path must be `self` and denotes that file itself. `args` is an ordered array of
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
whose bytes must match the digest. Network-enabled fetches use the version 3 extension described below. Ordinary outputs can be files or directories; the deterministic content-tree
encoding is specified below. Actual content hashes and discovered store references are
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
Build failures never register successful outputs. Locking, staging, and
publication recovery are specified below.

## Later IR

`SystemManifest` will describe a complete static system generation, including
its runtime services and activation inputs. `ServiceSpec` will describe a
lowered runtime service and its dependency and process supervision requirements.
Their complete fields and versions remain provisional until Phase 4; Steel's
composition graph is distinct from the supervisor's runtime graph.

## Phase 1 execution and storage

The current Rust library implements this contract for unprivileged Linux builds.
`Store::open` takes an exclusive advisory lock for the store's lifetime. A new
store must be an empty directory; a marker distinguishes it from other data.
The backing directory is trusted and private to the store owner: read-only mode
bits and verified hashes protect against accidental changes, not an owner who
can chmod or race store files. The SQLite database and store objects must remain
on the same reliable local filesystem, and callers must use the store lock.

`Store::build` takes a plan and an absolute path to a trusted Bubblewrap
executable. It requires the derivation's system to equal the Rust target used
to compile the store. Bubblewrap 0.12.0 is the tested namespace launcher; Linux
must permit unprivileged user, PID, mount, UTS, IPC, and network namespaces.
Failure to create any required namespace fails the build; there is no unsandboxed
fallback. Bubblewrap runs with a cleared host environment, null stdin, no
capabilities, no host home or shell, and only declared read-only input mounts. The
sandbox exposes `/dev/null` as a device for compiler and linker subprocesses;
it does not expose the host device tree. The build root contains a writable scratch `/ruix/store` and
`/tmp`; only declared named outputs may remain. It maps the invoking user/group
to uid/gid 0 inside the namespace and sets `SOURCE_DATE_EPOCH=1` and hostname
`ruix-build`. Nested user namespaces are not disabled on this host; the tested
kernel's mount restrictions and dropped capabilities remain part of the sandbox
boundary. These development sandboxes are not yet a production hardening claim.

The engine sets `RUIX_INPUT_<hex>` and `RUIX_OUTPUT_<hex>` to the logical path
for each label. `<hex>` is the uppercase two-digit hexadecimal encoding of
each ASCII byte of the label, making the mapping unambiguous. For example,
`out` maps to `RUIX_OUTPUT_6F7574`. `RUIX_` and `SOURCE_DATE_EPOCH` are reserved;
all other builder environment variables are explicitly declared. Output paths
are supplied this way because embedding an output's path in its own derivation
would create a hash cycle. The Rust store API is demonstrated in `crates/store/tests/phase1.rs`; the
Phase 2 CLI is documented in [the Steel package guide](phase2.md).

Outputs may be regular files or directories; a top-level symlink is rejected to
avoid following it when mounting an input. Nested symlinks are stored as links.
Other file types are rejected. Files are finalized as `0444` or `0555` depending
on whether any executable bit was set; directories are `0555`. A fixed output
must be a regular file and is checked against SHA-256 of its raw bytes.

The recorded content hash is SHA-256 of `ruix-tree-v1\n` followed by this
recursive binary encoding: a file is byte `f`, one byte (`0` or `1`) for
executability, an unsigned 64-bit big-endian byte length and its contents; a
symlink is byte `l`, a length and its raw target bytes; a directory is byte `d`,
an unsigned 64-bit entry count, then for each entry its name's byte length,
raw name bytes, and recursively encoded object. Directory entries are sorted by
raw name bytes. Ownership, timestamps, and other permissions are not hashed.
The content hash is separate from derivation identity and fixed-output SHA-256.
Reference metadata scans file contents and symlink targets for the fixed-width
store hash prefix of registered objects and the current derivation's outputs.
The scan is conservative: hash matches are recorded even if the name differs,
and an unknown well-formed store hash is rejected rather than silently omitted.
It does not follow links or scan seed bytes for references; this phase's seeds
are individual static artifacts with no declared runtime closure.

All outputs are staged under the locked store, validated, normalized and synced.
They are renamed into the backing store, the store directory is synced, and
one SQLite transaction registers all of them. A failed builder or output check
registers nothing. Store opening removes unregistered published objects and
abandoned staging entries after a crash; registered objects are retained. A
failed publication invokes the same recovery. Reuse checks output hashes and
read-only permissions; imported seeds are rehashed before execution. An exclusive
store-wide lock serializes competing operations, including competing builds of
the same derivation. The lock favors correctness over parallel build throughput.

## Phase 3 source input work in progress

A source download is an explicitly named, single-file store seed with an
expected SHA-256. Fetching happens outside ordinary build sandboxes. The
network client must reject unsuccessful HTTP responses, verify the complete
bytes against the declared hash before publication, and leave no registered
object on mismatch or transfer failure. A verified existing seed may be reused.
URLs are provenance; the verified bytes and seed name determine store identity.
This seed-import mechanism remains available alongside version 3 network
fixed-output derivations. These derivations explicitly set `network: true`, use
the `ruix-derivation-v3` identity domain, and have exactly one fixed output.
The builder shares the host network namespace and can contact local services;
its only filesystem inputs are the declared store inputs and runtime mounts.
The store verifies the output bytes before publication, including after a
successful network request. Ordinary derivations retain their isolated network
namespace. DNS configuration and any trust files must be declared inputs; the
builder inherits no host environment or implicit filesystem configuration.
The `ruix-fetch` builder accepts one HTTP(S) URL without credentials, rejects
HTTP errors, and limits downloads to 2 GiB. Its built-in TLS roots are part of
the builder seed. The `fetch-source` Scheme helper declares the builder,
resolver seed, URL and output hash.

`ruix-source` implements this restricted extraction as an ordinary builder:
`unpack-source` lowers to a derivation with explicit `unpacker` and `source`
seed inputs. The standalone `unpack-source` CLI is also available for local
inspection; it is not an isolated derivation by itself.

Archive extraction rejects absolute paths, parent traversal in entry names,
duplicate files, device nodes, special files, and entries exceeding the limits
of 100,000 entries and 4 GiB of extracted file bytes. Links are deferred until
regular entries are written. Relative symlinks are accepted only after their
entire link graph is checked for escapes and cycles; hard links must name an
in-tree regular file. Entries below symlinks, absolute link targets, and escaping
links are rejected. Extraction uses a fresh private staging directory and
publishes only after validation. Files are normalized to `0644` or `0755`,
directories to `0755`, and regular file and directory times to epoch second 1;
symlink timestamps are not normalized. The destination parent must be trusted
and exclusively controlled by the caller. These restrictions may reject valid
upstream archives.

`Store::closure` and `ruix closure` traverse and verify registered reference
metadata for roots. This is a store-reference closure only: it does not inspect
ELF interpreters, dynamic-library names, script interpreters, or external mutable
state. Such requirements must be represented as declared references and verified
with an isolated target execution before claiming a runnable profile closure.

### Provisional IR v2 runtime mounts

To execute GNU-host bootstrap tools while keeping the sandbox hermetic, an IR v2
derivation may carry `mounts`, an object keyed by sandbox destination. Each
value is `{"input":"LABEL","path":"self"}` for the root of a declared
input, or a slash-separated relative path within a declared directory input.
Phase 3 permits `/lib64/ld-linux-x86-64.so.2`, `/lib/ld-musl-x86_64.so.1`,
`/bin/sh` and `/lib/x86_64-linux-gnu`. The first three must be files and the
last a directory. Each is mounted read-only from a verified input. Other targets,
escaping relative paths, missing inputs, and symlink escapes are errors. No host
filesystem object is made visible implicitly. The derivation ID uses
`ruix-derivation-v2\n` when mounts are present; an empty mount object is omitted
from canonical serialization and retains the existing v1 identity. BuildPlan
v1 cannot contain mounts; v2 may contain mounted and unmounted derivations.
These aliases address build-host executables only and are not target libraries.

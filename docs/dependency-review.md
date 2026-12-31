# Workspace dependency review, 2026-12-30

Keep complex, interoperable machinery upstream when its implementation
can be pinned, tested, bounded and replaced. Keep decisions about who may
act, resource ceilings, durable state and failure handling in ruix. A small
library still needs a maintainer and an update path. Replacing a library
transfers all correctness, security and maintenance work to ruix.

This is an initial review of manifests, resolved features and selected
integration paths across 17 members. It does not certify the transitive
sources or deployed binaries.

## Follow-up on the first two findings

The [proxy](../crates/proxy/src/lib.rs) now gives each HTTP redirect listener
an independent 4,096-permit budget, matching the TLS listener count.
Excess sockets close before HTTP parsing or task creation. The task holds
the permit through connection teardown. A one-slot test exercises saturation,
disconnect and a subsequent 308. The [pinned package patch](../scheme/lib/bash/ruix-web-redirect.patch)
carries this to ruix-web. Keep this optional service for HTTP clients.
Native ruix-connect does not need this proxy.

The original 431-pin scan reported five maintenance-only rows (bincode,
bitmaps, chrono, im-rc and proc-macro-error2) and one for unmaintained
sized-chunks 0.6.5 with [RUSTSEC-2026-0255](https://rustsec.org/advisories/RUSTSEC-2026-0255.html).
Steel 0.8.3 uses im-rc for non-sync vector operations. Vector splitting
can invoke the affected Chunk methods. A destructor panic during removal
is required and triggering one from a recipe has not been established.

No fixed upstream release was listed. The [workspace copy](../vendor/sized-chunks/)
retains the MPL license and applies the same [patch](../scheme/lib/bash/sized-chunks-0.6.5.patch)
as the pinned R5 build. All seven affected operations remove elements
through existing pop methods before invoking destructors. Back removal
and inline clearing can change destruction order. No new unsafe code.
The ring buffer is disabled in ruix but enabled in the regression suite.
The [test](../vendor/sized-chunks/tests/unwind.rs) checks exactly-once
destruction across unwinding. Run from the repository root with

```sh
RUSTFLAGS='--cap-lints warn' cargo test --locked --manifest-path vendor/sized-chunks/Cargo.toml --features ringbuffer
```

The lint cap handles upstream tests denying modern attribute and dead-code
warnings. The root scan covers 430 registry pins. CI separately scans the
[original identity](../security/sized-chunks-upstream.lock) and test lock.
The inventory hashes the patched source, manifest and patch. Reproduce
by extracting the pinned crate, applying the patch with `patch -p1` and
comparing src with the vendored copy. The evaluator maintainer should
recheck at each Steel update and remove both overrides when upstream
eliminates the affected dependency. Other packaged applications with
their own locks require separate review.

## Remaining feature review

Compare minimal builds of the [builder](../crates/builder/Cargo.toml)
   with ELF-only goblin features and the [Wasm host](../crates/wasm/Cargo.toml)
   without unused direct hyper-util. Check unified features and test ELF
   rejection, component networking and egress policy before accepting a
   reduction. Removing one direct edge need not remove the code.

## Ownership by input and authority

| Members | Delegate | Keep and test in ruix |
|---|---|---|
| proxy, acme | HTTP parsing, TLS, ACME and certificate encoding | Bound both listeners, constrain upstream routes and forwarded headers, isolate DNS credentials. ACME P-256 keys remain a classical interoperability dependency even with hybrid transport. |
| connect | Reviewed primitives and reference TLS provider | Offline grant scope, pre-admission silence, replay, revocation and per-session budgets. Keep smoltcp isolated per the [transport review](application-transport/review.md). |
| wasm | Wasmtime, WASI and HTTP codecs | Guest capabilities, address filtering, outbound policy, memory, deadlines and cancellation. Test denied egress with real components. |
| net, devices | libc for OS interfaces | Retain narrow DHCP and uevent decoding. Test truncated input, source checks and bounded work before privileged changes. |
| supervisor, activator | OS process, mount and socket mechanisms | Peer credentials, lifecycle, sandbox setup, rollback and secret handling. Test partial failures and permission denial in namespaces. |
| cli, store | SQLite, serialization and OS interfaces | Daemon peer identity, request limits, roots, transactions and deployment authorization. Review native SQLite separately. |
| builder, source | Bubblewrap, ELF decoding, archive and compression codecs | Declared mounts, executable closure, extraction paths, links, sizes and cleanup. Exercise malformed fixtures and interrupted builds. |
| channel, substitute, crypto | Git, zstd, hashes and signature primitives | Pin trust roots, enforce signature combinations, channel continuity, authenticated content and downgrade refusal. Test each rejected trust transition. |
| evaluator, common | Steel and serialization libraries | Constrain evaluation inputs, version and validate the IR, test determinism and resource use. Keep evaluation outside PID 1. |

## Review a change

Run `python3 security/dependencies.py` (Python 3.11+ and Cargo). CI checks
the [inventory](../security/workspace-dependencies.txt) before compilation.
It uses locked Cargo trees for Linux x86-64 GNU, normal and build edges,
each default member separately, the workspace together and connect with
private-tls. A star marks direct use by that profile. Rows group matching
versions and feature sets. The checksum section includes test and inactive
pins. New non-registry sources require explicit checker review. This checks
drift against the committed snapshot. A changed snapshot still needs review.

* Generate a candidate with `python3 security/dependencies.py --print > /tmp/ruix-deps.txt`.
  Compare with `diff -u security/workspace-dependencies.txt /tmp/ruix-deps.txt`.
  Use `cargo tree --locked -p ruix-cli -i sized-chunks` or the relevant
  member and dependency to locate each changed path.
* Record who can supply input, privileges, native code, build scripts,
  procedural macros, new features, release activity, advisory handling,
  alternatives and who can patch or remove it. For high authority changes
  require source review of the affected paths and failure tests. Exceptions
  need an owner, rationale, containment and a date for reconsideration.
* Run `ruix lint --cve --cargo-lock Cargo.lock`, focused tests and workspace
  checks. Review warnings even on success. After review copy the candidate
  into the inventory and rerun the checker. Keep the decision with the diff.

The inventory does not record every parent edge or prove code reachability.
Check target-specific and deployment builds separately, including musl,
Android, Wasm guests, recipe-pinned releases, native libraries, external
tools and the [research lockfiles](application-transport/assurance.md).

## Connect follow-up, 2026-12-31

The Connect maintainers reuse the workspace's sha2 0.10.9 for trusted
offline policy fingerprints and the bounded private TLS identity. No new
workspace version, build script, procedural macro or native component is
introduced by this dependency. The inventory records the existing default
feature path for both Connect configurations. Retain the private handling
of fingerprints. Restore and credential mismatch tests exercise rejection.
The workspace lock scan reported the same five maintenance warnings.

The isolated provider's development graph now includes SurrealKV 1.2.0,
Tokio and the Connect crate. SurrealKV brings native compression build
dependencies including zstd-sys. Only synthetic lab data enters this worker.
The provider lock scan reported the proc-macro-error2 maintenance warning.
No database dependency is added to the installed gateway or workspace
library. Before packaging, review the complete musl dependency graph and
revisit the [storage decision](application-transport/roadmap.md).

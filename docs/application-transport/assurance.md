# Dependency review for ruix-connect

The [security contract](../../crates/connect/SPEC.md) applies equally to
local code, vendored code and crates. A small dependency graph helps scope
review. Download counts and an empty advisory report cannot establish how
much scrutiny a particular feature or target received.

## Required record for each production candidate

Before accepting a dependency or writing a replacement, record all of the
following in the change. Unresolved items block production adoption.

* Name a ruix maintainer responsible for fixes, the upstream reporting
  channel, release history, current maintainers, security reports and any
  independent reviews covering this version, features and target. Record
  gaps and a replacement or maintenance plan if upstream disappears.
* State the exact function required, alternatives, license, pinned source,
  checksum, features, reachable code before and after authentication,
  build scripts, proc macros, native libraries and transitive additions.
  Compare Linux and Android release builds separately. Disable unused modes.
* Identify reviewers and inspected revisions. Review parsing, unsafe code,
  FFI, panic paths, allocation, timing assumptions, randomness and erasure.
  Review build-time code before executing it. Inspect source changes and
  ownership changes at every upgrade. Require independent protocol review
  for composition changes, even if every primitive stayed the same.
* Attach positive and negative vectors, interoperability results, fuzz and
  failure tests, proof coverage and assumptions. Record compiler, linker,
  target, recipe and independent clean build hashes. Resolve differences
  before promotion. Vendored code still needs an upstream mapping and
  advisory coverage. Local code needs a named reviewer and regression suite.
* Check OSV on each candidate lockfile before adoption and weekly thereafter.
  Monitor upstream releases and disclosures directly, including native
  libraries outside Cargo. Assign findings immediately. Disable exposure
  for unresolved security-impacting issues. Record affected paths, fixes,
  retests and any time-limited exception with owner and expiry.

## Current disposition

| Component | Allowed scope | Open review |
|---|---|---|
| ruix grant and admission code | Experimental crate | Prove more executable transitions and exercise cancellation with real I/O |
| Clatter 2.3.0 | Separate Noise reference fixture | Independent hybrid vectors, composition review, maintenance evidence |
| KCP 0.6.0 | Authenticated lab frames | Resource limits, congestion behavior, streaming and lifecycle |
| smoltcp 0.14.0 | Isolated authenticated datagram comparison | IPv4 and TCP parser scope, recovery traffic, buffer costs and maintenance |
| OpenSSL via openssl 0.10.83 | Private TLS experiment and lab control | Native build provenance, Android, callback and secret lifetime review |
| Proposed fixed Rust handshake | No implementation selected | Wire specification, independent review and vectors, ownership, proofs and tests |

Keep established primitive implementations. Prefer owning the small grant,
framing and lifecycle decisions that Verus can check directly. A local
handshake still needs all the evidence above. No row has production approval.

## Repeat the input and build checks

From the repository root run the delivery lockfile through ruix. Then use
Python 3.11 or newer and Cargo on Linux x86-64.

```sh
target/debug/ruix lint --cve --cargo-lock docs/application-transport/delivery/Cargo.lock
cd docs/application-transport/delivery
cargo fetch --locked
python3 assure.py
python3 assure.py --rebuild
```

[The checker](delivery/assure.py) requires exact direct pins, registry
sources and checksum fields. It compares the manifest and lockfile digests
and all four normal/build [feature inventories](delivery/inventory.txt) from
[Cargo tree](https://doc.rust-lang.org/cargo/commands/cargo-tree.html).
Inspect changes with `python3 assure.py --print | diff -u inventory.txt -`.
Only update the snapshot after reviewing the diff. The weekly
[workflow](../../.github/workflows/cve.yml) checks this snapshot in addition
to the separate OSV scans. Neither check authenticates the reviewer or
detects tampering with a local compiler or unpacked registry cache.

The local scan found zero advisories across 81 delivery lockfile crates.
Negative controls rejected an empty inventory, an unpinned KCP dependency
and a changed registry source. Two fresh target directories using Rust and
Cargo 1.100.1 produced identical unstripped default Noise compare binaries
with SHA-256 `024a435058ec0f967a2b615b8341d0eef67a19263ddb102f8bcebba91639b04e`.
The tls,smoltcp binary also matched across two clean builds with SHA-256
`3849fda4f6f393331e6b94ce0e6bf61bae015164f3ac43797cf1461107a87c2e`.
The checker rejected a SMOLTCP_IFACE_MAX_ADDR_COUNT override. See the
[source review](review.md) for scope and outstanding gates.
Cargo ran frozen with incremental compilation and Rust wrappers disabled.
Both builds shared host tools, sources and environment. Independent hosts,
ruix sandbox builds, independent native library builds and Android remain untested here.

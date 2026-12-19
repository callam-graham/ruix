# Phase 26 measurements (2026-12-19)

## `ci.yml`, job `test` (warm Rust cache)

| Step | Before (run 50509400356) | After (run 50529095656) |
|---|---|---|
| `cargo check --workspace --all-targets` | 11 s | 11 s |
| Validate recipes (`check-recipes`, includes compiling `ruix`) | 284 s | 25 s |
| Tests (`cargo test --workspace`) | 649 s | 132 s |
| Whole job | about 16 min | about 3.7 min |

Local (2-core development host), one evaluation of
`scheme/systems/router.scm`: debug build 10.8 s before, 2.9 s with
optimised dependencies; release 0.7 s. `ruix check-recipes` in release:
38 s before, 9.2 s with one engine per thread and memoised derivation IDs.

## `chain.yml`

Before: the `hardware` stage (run 50417825485) spent 830 s restoring the
store artifact (42 GB store, 17.7 GB compressed), 249 s packing and 151 s
uploading it, around 2873 s of building.

After (run 50527600354, commit cb1d20e, every stage from an empty store
substituting from the `substitutes-*` releases; nothing needed building):

| Stage | Duration | Stage | Duration |
|---|---|---|---|
| r2-system | 93 s | glibc | 204 s |
| r3 | 109 s | build-systems | 228 s |
| r4-llvm | 111 s | services | 73 s |
| r4-rustc | 112 s | wasm-llvm | 105 s |
| r4-run | 101 s | wasm-rust | 114 s |
| r4-1-91 | 78 s | wasm-services | 63 s |
| r4-1-95 | 89 s | databases | 77 s |
| r4-llvm22 | 89 s | apps | 89 s |
| r4-1-98 | 86 s | hardware | 59 s |
| r5 | 72 s | | |
| r6 | 92 s | | |

All 20 stages passed; each published nothing new ("published 0
output(s)"). Building on substitutes was checked locally first: a changed
GNU Hello built on a toolchain substituted from the releases ("built 1,
substituted 39"; a 1.8 GB store).

Found on the way: with stages taking minutes, the old
`publish-substitutes.sh` (one API request per released info document) went
past the workflow token's hourly API allowance, which also failed a Pages
deployment; it now lists asset names, one query per release, and waits
for the allowance when it is low.

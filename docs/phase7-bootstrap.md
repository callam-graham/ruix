# Phase 7: Guix-style source bootstrap

Phase 7 reduces the trusted binary seed step by step, using established
bootstrap projects and Guix's chain as the design reference (plan.md §6,
Phase 7). This plan comes from the Claude Opus 5.5 architecture review in
[`docs/phase6-review-opus55.md`](phase6-review-opus55.md) (§4 and §5). Read that
document for the reasoning; this file records the agreed plan and how each gate
is measured.

## Status

| Slice | Content | State |
|---|---|---|
| P7-1 | `ruix seeds` closure report, `--json`, `--inventory`, recorded seed origins | Done |
| P7-2 | Engine prerequisites: pure Steel language with imports, IR v5 freeze, single-entry chain builds, recipe lint | Done ([IR v5](ir-v5.md)) |
| R2.1 | stage0-posix 1.9.1 from its hex0 seed, plus a functional check derivation | Done (gate record below) |
| R2.2+ | GNU Mes, TinyCC, musl, GCC on top of stage0 | Next |
| R1, R3–R6 | Remaining ladder steps | Not started |

This host no longer has the Buildroot-era Phase 6 store, so the R2 chain is
being built from the stage0 seed upward instead of replacing seeds inside the
Phase 6 closure. The Phase 3–6 recipes in `scheme/packages/` still evaluate
but can't be rebuilt here; R2 supersedes their Buildroot SDK seed. Phase 6
remains open (Rust/Cargo, binutils and GCC stage 2, the support tools).

## Engine work needed before the ladder

From review §4 ("Engine work needed first"):

- [x] Steel imports and pure functions, using a curated pure prelude instead of
  the constructor allowlist (P7-2, `crates/evaluator/src/language.rs`).
- [x] Packages referenced by name. `ruix check-recipes` rejects raw derivation
  IDs and `/ruix/store/...` literals in `scheme/lib/` and `scheme/chains/`.
  The legacy `scheme/packages/` recipes are reported as warnings (26 findings);
  they are retired by R1/R2 rather than rewritten, because they can't be
  rebuilt without the old store.
- [x] A single entry point that builds a whole chain: `ruix build
  scheme/chains/<chain>.scm` fetches declared sources itself and builds every
  stage. New chains need no `prepare-*.sh` script.
- [x] Freeze IR v5 ([`docs/ir-v5.md`](ir-v5.md)).
- [x] `ruix seeds <module.scm>` prints the transitive seed closure (P7-1).
- [x] A machine-readable trust inventory of every registered seed, including
  the `ruix-*-build` helpers (P7-1: `ruix seeds --inventory --json`). Seed
  origins now record a declared `source`/`binary` content kind.
  - Still open: host image tools (`mke2fs`, `mtools`, `syslinux`, `debugfs`)
    are invoked directly by `ruix image` and are not store seeds, so the
    inventory cannot see them yet. They remain in the R6 scope.
- [x] Functional checks committed as test derivations: `stage0-posix-check`
  compiles and runs a C program with the built toolchain, and
  `bootstrap/test-source-chain.sh` rebuilds a chain in two fresh stores.

## R2.1 gate record: stage0-posix (2026-11-27)

- **Source:** `stage0-posix-1.9.1.tar.gz`, SHA-256
  `f4fdda675de90ab034fd3467ef43cddff61b3d372f8e0e5c2d25d145f224226f`, from the
  upstream GitHub release. Its detached signature verified as a good signature
  from Andrius Štikonas (key `EDC380C0F1D53EF8D1A647F10C0331D5228A3B62`,
  fetched from keyserver.ubuntu.com into a throwaway keyring; the key is not
  otherwise certified).
- **Trusted executable bytes:** `hex0-seed` (229 bytes) and
  `kaem-optional-seed` (618 bytes) inside that archive. Nothing from the host
  is mounted in the sandbox: no shell, libc, loader or tools.
- **Built:** hex2, kaem, catm, M1, M2-Planet, M2-Mesoplanet, blood-elf,
  get_machine and the mescc-tools-extra utilities (mkdir, untar, ungz, unbz2,
  unxz, sha256sum, match, cp, chmod, rm, replace, wrap).
- **Checks:** upstream's `sha256sum -c amd64.answers` runs inside the build
  under `kaem --strict`. The `stage0-posix-check` derivation compiles a C
  program with the new M2-Mesoplanet, runs it, and verifies the transcript
  with the new sha256sum; a wrong expected hash fails the build.
- **Reproducibility:** `bootstrap/test-source-chain.sh scheme/chains/stage0.scm`
  builds the chain in two fresh stores; all three outputs are bit-identical
  (`stage0-posix-out` `5552d10a…`). Build time is about 20 s.
- **Records:** [`phase7-records/r2-stage0-posix/`](phase7-records/r2-stage0-posix/)
  holds `seeds.json` (closure: one `fetched` source archive, no external
  inputs, nothing host-provided), `inventory.json` and `outputs.txt`. There is
  no "before" document, because this chain starts a new closure; the seeds it
  will replace (the Buildroot SDK, BusyBox and the musl loader) are reported
  in the R2 completion record once a GCC built from this chain exists.

## Trust-reduction ladder

Copied from review §4:

| Step | Replace | New source chain | Main risks |
|---|---|---|---|
| **R1** | Host-copied GNU bits (loader, the libs bundles, CRTs, mawk, make, perl-seed, bison/flex `.deb`s, Alpine libelf) and the about 20 `ruix-*-build` helpers | Rebuild from source with in-store GCC; migrate the helpers to Steel recipes | Kernel build tooling (Perl, libelf). Hidden dependencies on the host. |
| **R2** | Buildroot SDK `d5d85d17…`, BusyBox `b7b1e25a…`, musl loader `54e966cc…` | Use **live-bootstrap / stage0-posix** as the reference: it's built on musl, which suits ruix better than Guix's glibc-based chain. hex0 → … → M2-Planet → mescc-tools → GNU Mes → TinyCC → musl → old GCC → GCC 13 | Its scripts assume fixed paths, so they need patching for the `/ruix/store` layout. The amd64 Mes/stage0 path is less proven than i386. Builder argv must work without `/bin/sh`. |
| **R3** | The Python, Perl and cmake seeds | Build them from source on the R2 toolchain | Pre-generated files inside source tarballs. Record a policy for them. |
| **R4** | Rust 1.98.1 binary components (`e974f036…`, `ea1de9f9…`, `fa3ff450…`, `bd9f3588…`) | **mrustc** + minicargo → rustc 1.74 (or whichever version current mrustc supports) → one derivation per version up to 1.98.1, sharing an in-store LLVM across compatible versions, as Guix does | mrustc on a musl host is less exercised, so try it early. About 25 sequential builds at several hours each on 2 cores. Run GC between steps. |
| **R5** | Host-built `ruix` (rustc 1.99, glibc) and `/usr/bin/bwrap` | Build ruix (steel-core, rusqlite's bundled SQLite, vendored crates as a fixed-output vendor derivation) and bwrap from the chain. Re-run the whole chain with them and require **identical derivation IDs and output hashes**. Evaluate all Steel modules with the old and new ruix and require byte-identical IR. | A matching fixed point doesn't remove trust in the first orchestrator (Thompson). Optionally cross-check the stage0 steps with a second, independent orchestrator. |
| **R6** | Host `mke2fs`, `mtools`, `syslinux`, `debugfs` | Build them in the store (syslinux needs nasm); `ruix image` calls store paths | Syslinux build quirks. |

Final trust boundary to aim for (review §4):
- The stage0 hex0 (plus kaem) seed bytes, and upstream source archives pinned by
  SHA-256.
- The orchestrator binary used for the first run, plus bwrap, the host kernel,
  and the CPU/firmware (SeaBIOS/QEMU).
- The booted kernel, built from source.

Limits that remain are stated explicitly. No seed-size target is set in advance.

## Measurement: `ruix seeds`

```sh
ruix seeds [--json] <module.scm> [--store DIR]   # transitive seed closure of the module's roots
ruix seeds --inventory [--json] [--store DIR]    # every seed registered in a store
```

`ruix seeds <module.scm>` evaluates the module the same way `ruix eval` does.
It then walks `Input::Derivation` edges from the plan's roots and lists every
`Seed` and `SeedTree` input it reaches. Each seed's provenance is looked up in
the store database. If no store exists at `DIR`, nothing is created and every
seed is reported as `unregistered`.

Derivation inputs that point at IDs outside the module, such as the raw
`derivation-input` IDs in `rust.scm`, are listed as **external inputs**. Their
seeds are not visible to the walk. A closure is complete only when it has no
external inputs, which is the engine prerequisite "packages referenced by
name".

### Recorded provenance

The store's `seeds` table (path, sha256, name) records only which bytes were
registered. This slice adds an additive `seed_origins (path, kind, location)`
table:

- `import-seed` records `host-path` with the absolute source path. The path is
  stored as given, without resolving symlinks, so `/lib64/ld-linux-x86-64.so.2`
  stays as written.
- `fetch-source` records `fetched` with the URL. It does this even when the
  bytes were already present.

Every import adds its origin, so re-running an import fills in the origin for a
seed that was registered earlier. Failed hash verification records nothing.
Origins are stored as raw facts, and classification happens when the store is
queried:

| Provenance | Meaning | Marker |
|---|---|---|
| `fetched` | Downloaded by `fetch-source` and pinned by SHA-256 | |
| `host-system` | Copied from `/usr`, `/lib*`, `/bin`, `/sbin`, `/etc` or `/opt`: raw host binaries (make, mawk, the glibc loader, CRT objects) | `!` |
| `local-file` | Copied from any other host path: locally built `ruix-*` helpers, Buildroot outputs, archives downloaded outside the store | `!` |
| `unrecorded` | Registered before origins were recorded | |
| `unregistered` | Referenced by the module but absent from the store | |

When the same bytes have several origins, the strongest one is reported, in
the order `fetched` > `host-system` > `local-file`. All recorded origins are
still listed.

The `!` marker (`host_provided: true` in JSON) flags the R1 trust-reduction
targets. A `local-file` origin can still be an upstream archive, for example a
Buildroot `dl/` tarball imported from disk. Fetching it again with
`fetch-source` and its pinned URL upgrades it to `fetched` without changing
any derivation identity, because seed paths depend only on name and hash.

### Text format

There is one header line, then one tab-separated row per seed:
`<marker> <provenance> <name> <store-path> <sha256> <origins|->`. After the
rows come a `counts:` line and any `external input` lines. Rows are ordered by
store path.

### JSON format (stable)

`ruix-seeds-v1` contains `derivations` (root names), `roots`
(`name`/`id`/`output`), `closure_derivations`, `seeds`, `counts` and
`external_inputs`. Each entry in `seeds` has `name`, `path`, `sha256`, `form`
(`file`|`tree`), `provenance`, `host_provided`, `origins` (`kind`/`location`,
sorted) and `used_by` (derivation names, sorted).

`ruix-seed-inventory-v1` contains `seeds` (the same fields, without `form` and
`used_by`) and `counts`.

Seeds are sorted by store path. `counts` always contains all five provenance
keys. For a given module and store, the output is byte-identical whatever the
option order or ambient environment (`crates/cli/tests/phase7_seeds.rs`).

## Role of the measurement in each gate

The Phase 7 completion gate requires recording the old and new trusted binaries
and hashes for every reduction, plus a reproducible validation procedure. The
gate procedure for each step is:

1. **Before.** Commit `ruix seeds --json <entry>.scm` for the step's entry
   module, and `ruix seeds --inventory --json`, as the baseline.
2. **Replace.** Land the new source chain through the normal package/system
   build.
3. **After.** Commit the same two documents again. The diff must show exactly
   the targeted seeds removed, or moved from `!` to `fetched` source archives.
   No new `host-system`/`local-file` seeds may appear, and `external_inputs`
   must not grow.
4. **Compare outputs** as review §4 specifies: R2 GCC against Phase 6 GCC, R4
   Rust against Phase 6 Rust, and R5 fixed-point derivation IDs and output
   hashes.

What each step needs from the measurement:

- **R1:** The `host-system` and `local-file` rows of the inventory define the
  work list. These include `/usr/bin/make`, `/usr/bin/mawk`,
  `/lib64/ld-linux-x86-64.so.2`, the CRT objects and the unlisted `ruix-*-build`
  helpers. R1 is done when the closures of the Phase 6 entry points contain
  none of them.
- **R2:** The SDK, BusyBox and musl-loader seeds disappear from the closures.
  The only remaining non-source seeds are the stage0 hex0/kaem bytes.
- **R3 and R4:** The Python, Perl, cmake and Rust component seeds disappear.
  Every remaining seed is `fetched` source.
- **R5:** Run the inventory and closure documents with the old and the rebuilt
  ruix. They must be byte-identical, along with the evaluated IR.
- **R6:** This needs `ruix image` to take its tools from store paths. Until
  then the image tools sit outside the inventory, as noted above.

The existing bootstrap stores were populated before origins were recorded, so
their seeds currently show as `unrecorded`. Re-running the `prepare-*.sh`
imports with the current CLI, or re-fetching the pinned URLs, fills in their
origins. Doing so does not change any store path.

# Findings B: bootstrap and trust root; packages and build systems; importers, updaters, lint and CVE; architectures

`GUIX/` is Guix master at commit 173a766c468d5e992c000f202337cadd1674815a (2026-12-10); `RUIX/` is this repository at commit 824d3d1. Citations are `path:line` and were checked by reading the line. See [the summary](../guix-comparison.md) for provenance and the ranked shortfalls. Counts were made with `grep -c`/`wc`, and ruix derivation counts come from `ruix eval` over every `scheme/chains/*.scm` (a light evaluation with no builds).

---

## 1. Bootstrap and trust root

### Guix

- **Full-source bootstrap, x86 only.** The manual says "For `i686-linux` and `x86_64-linux`, Guix now features a full-source bootstrap", rooted in stage0's `hex0-seed` (GUIX/doc/guix.texi:60069-60071). It runs hex0 → hex1 → M0 → hex2 → M1 → mescc-tools → M2-Planet → Mes, then a "more traditional C-based bootstrap" (GUIX/doc/guix.texi:60098-60103). It uses historical intermediate packages: gcc-2.95.3, binutils-2.14, glibc-2.2.5, gzip-1.2.4, tar-1.22 (GUIX/doc/guix.texi:60112-60116). "Work is ongoing" for arm, aarch64 and the Hurd (GUIX/doc/guix.texi:60134-60135).
- **The code.** `stage0-posix` is described as having "no binary inputs except those from `bootstrap-seeds, for x86 a 357 byte binary seed`" (GUIX/gnu/packages/commencement.scm:351-353). Its `supported-systems` are i686, x86_64, aarch64 and riscv64 (commencement.scm:365-367). `mes-boot` supports only i686, x86_64 and riscv64 (commencement.scm:439). The later mesboot steps support only i686 and x86_64 (for example commencement.scm:626, 679, 858). `%bootstrap-inputs+toolchain` uses the Mes-built toolchain only on i686/x86_64; every other system falls back to `%bootstrap-inputs`, the traditional binary GCC, glibc and Binutils tarballs (commencement.scm:1973-1980).
- **x86_64 is bootstrapped as i686**, as in ruix: Mes is configured with `--host=i686-linux-gnu` on x86_64 (commencement.scm:466-471), and a comment says "also for x86_64-linux, we are still on i686-linux" (commencement.scm:1741).
- **Scheme-only bootstrap.** Gash and Gash-Utils replace Bash, Coreutils, Awk, Grep, Gzip, Sed and Tar early on (GUIX/doc/guix.texi:60105-60110). `gash-boot` runs on `#:guile %bootstrap-guile` (commencement.scm:204-212).
- **Binary seeds that remain in Guix.**
  - `%bootstrap-guile`, "The Guile used to run the build scripts of the initial derivations. It is just unpacked from a tarball containing a pre-built binary" (GUIX/gnu/packages/bootstrap.scm:591-594). For x86_64-linux this is the default case, `/20131110/guile-2.0.9.tar.xz` (bootstrap.scm:378-397).
  - The static `bash`, `mkdir`, `tar` and `xz` "bootstrap executables" that unpack it (bootstrap.scm:75-79; manual GUIX/doc/guix.texi:60176-60182).
  - The guix-daemon and the host Guile that evaluates the package graph are trusted, as with any Guix build.
- **Rust via mrustc.** "mrustc's only purpose is to be able to bootstrap Rust" (GUIX/gnu/packages/rust.scm:139-140). There are three mrustc-built bootstraps:
  - `rust-bootstrap-1.54` (rust.scm:201): x86_64, aarch64, riscv64 and powerpc64le (rust.scm:379-380).
  - `rust-bootstrap-1.74` (rust.scm:385).
  - `rust-bootstrap-1.90` (rust.scm:570): x86_64 only (rust.scm:565).

  `rust-1.91` is built with `rust-bootstrap-1.90` when it is supported (rust.scm:1843-1846, 1937-1942). Otherwise it falls back to the older ladder, where `rust-1.75` uses `rust-bootstrap-1.74` (rust.scm:1376-1381). Each version is then built from the previous one, up to `rust-1.98` (rust.scm:2345-2348). The public `rust` is 1.98 (rust.scm:2420-2421). On x86_64 the ladder is therefore mrustc → 1.90 → 1.91 … → 1.98, the same shape as ruix's.
- **`guix challenge`** compares the local build's hash of a store item with the hashes that one or more substitute servers report. It lists differing files and summarises the identical, differing and inconclusive counts (GUIX/doc/guix.texi:18015-18080). It has `--diff` (GUIX/guix/scripts/challenge.scm:480) and `--verbose` (challenge.scm:503). Related options: `guix build --check` (GUIX/guix/scripts/build.scm:511) and `--rounds` (build.scm:267). Challenge is how a user turns reproducibility into a check on a *substitute server*. It is not part of the bootstrap itself.
- **No seed-inventory command.** Guix has no command that lists a package's binary seeds. The manual points to `guix graph -t derivation` on `%bootstrap-gcc` or `%bootstrap-mes` (GUIX/doc/guix.texi:60153-60164). `grep seed guix/scripts/*.scm` finds only random seeds in offload.scm.

### ruix

- **Trust ladder R1-R6, all done** (RUIX/docs/phase7-bootstrap.md:10-24). R2.1 builds stage0-posix 1.9.1 from its seeds. The "trusted executable bytes" are `hex0-seed` (229 bytes) and `kaem-optional-seed` (618 bytes) inside the pinned archive. "Nothing from the host is mounted in the sandbox: no shell, libc, loader or tools" (phase7-bootstrap.md:102-104). The recipe is RUIX/scheme/lib/stage0-posix.scm:23 (version), :69 (AMD64 variant) and :73 (x86 variant).
- **Chain.** It follows live-bootstrap, the i386 path (phase7-bootstrap.md:191-193): Mes 0.28 → TinyCC → musl 1.1.24 → binutils 2.30 → GCC 4.0.4 → 4.7.4 → a GCC 10.5 cross compiler to x86_64-musl → native GCC 13.4.0 (phase7-bootstrap.md:17-18). R2.12 builds the system packages on that toolchain (phase7-bootstrap.md:19). `live-bootstrap-check` derivations compare outputs with live-bootstrap's published checksums (RUIX/scheme/lib/live-bootstrap.scm:61). Guix has no comparable cross-check against a second project.
- **Rust.** mrustc 0.12.0 → rustc 1.90.0 → run_rustc 1.90.0 → x.py 1.91.1 … 1.98.1, with LLVM 20 and 22 built in-store (RUIX/scheme/lib/rust-bootstrap.scm:1-4, 83-86; phase7-bootstrap.md:21). The gate was three independent from-hex0 runs with 127 outputs bit-identical and a seed closure of 63 fetched sources (phase7-bootstrap.md:21; RUIX/docs/phase7-records/r4/gate/outputs.txt, 127 lines).
- **No interpreter seed.** ruix's builders are the stage0 programs themselves: for example, the R5 plan's first builder is `stage0/bin/kaem`. Archive unpacking is the orchestrator's `unpack` builtin (RUIX/scheme/core/records.scm:152-155), so there is no Guile-, bash- or tar-equivalent binary seed. The trust moves into the orchestrator. The stated remaining trust is (phase7-bootstrap.md:60-66):
  - the hex0 and kaem bytes;
  - the SHA-256-pinned source archives;
  - the first host-built `ruix` binary with the host kernel and Bubblewrap;
  - the host `/bin/sh` that the Syslinux installer calls;
  - the demo setgroups shim;
  - the CPU, firmware and QEMU.

  R5 rebuilds ruix and Bubblewrap from source and reaches a fixed point, with identical store paths and outputs (phase7-bootstrap.md:22).
- **Measurement.** `ruix seeds [--json] <module.scm>` and `ruix seeds --inventory` (RUIX/crates/cli/src/main.rs:818, handler at :154; docs phase7-bootstrap.md:647-721). The `seed_origins` table is in RUIX/crates/store/src/inventory.rs:3. Before and after documents are in RUIX/docs/phase7-records/ (r1, r2.12-system, r2-gcc-13.4.0, r2-stage0-posix, r3, r4/gate, r6).
- **Reproducibility checks.**
  - `bootstrap/test-source-chain.sh` builds in two fresh stores, or against `RUIX_REFERENCE_STORE` or `RUIX_REFERENCE_OUTPUTS` (RUIX/bootstrap/test-source-chain.sh:4-25).
  - `reproduce.yml` rebuilds R2.12 from hex0 monthly (cron at RUIX/.github/workflows/reproduce.yml:21) and compares the result with `docs/phase7-records/r2.12-system/gate/outputs.txt` (reproduce.yml:54-58).
  - `reproduce-r4.yml` runs on demand only, from hex0 to rustc 1.98.1, with `source_tools` (RUIX/.github/workflows/reproduce-r4.yml:6-20). Comparing two runs is manual: it records `outputs.txt` and the seeds documents (reproduce-r4.yml:247-252).
  - `bootstrap/test-substitute-trust.sh` rebuilds a sample locally and compares it with the published release (RUIX/bootstrap/test-substitute-trust.sh:228-240).
- **No `challenge`.** There is no user-facing challenge command, `--check` or `--rounds`: `grep challenge\|--check\|--rounds crates/cli/src` finds nothing.

### Status

| sub-feature | Guix ref | ruix ref | status | note |
|---|---|---|---|---|
| Source bootstrap from hex0 on x86 | commencement.scm:351-367; guix.texi:60069 | phase7-bootstrap.md:16-19 | present | Both bootstrap x86_64 through i686 code. ruix's chain is musl/live-bootstrap; Guix's is glibc/Mes |
| No interpreter binary seed for builders | bootstrap.scm:591-594, 75-79 (Guile 2.0.9 plus static bash, mkdir, tar, xz remain) | records.scm:152-155; phase7-bootstrap.md:60-66 | different by design (ruix smaller) | ruix trusts the orchestrator binary instead, cross-checked by the R5 fixed point |
| Source bootstrap on other architectures | stage0-posix covers aarch64 and riscv64 (commencement.scm:365-367); mes-boot covers riscv64 (:439); the rest use binary seeds (:1973-1980) | x86_64 only (platform.scm:3) | missing | Guix's own coverage beyond x86 is partial too |
| Rust from source via mrustc | rust.scm:201, 385, 570, 1843-1946 | rust-bootstrap.scm:1-4, 83-86 | present | Same ladder on x86_64: 1.90 → 1.98 |
| Seed-closure report and inventory | none (only `guix graph`, guix.texi:60153) | main.rs:818; phase7-bootstrap.md:647 | present (ruix ahead) | |
| Cross-check against another project's checksums | none | live-bootstrap.scm:61 | present (ruix ahead) | |
| Periodic from-seed rebuild in CI | (ci.guix.gnu.org builds; not in tree) | reproduce.yml:21; reproduce-r4.yml (dispatch only) | partial | R4 has no schedule and no automatic comparison |
| `challenge` against substitute servers | challenge.scm:480; guix.texi:18015 | none | missing | Only gate scripts compare |
| `build --check` / `--rounds` | build.scm:511, 267 | none | missing | |

### Shortfalls

1. **No `ruix challenge` / `ruix build --check`.**
   - Severity: security/correctness.
   - Effort: S-M.
   - Design: Rust and static IR help. Output hashes are already recorded per path (`outputs.txt` format), and substitutes carry signed content hashes.
   - Follow-up: add `ruix challenge <module>[:root] --substitute-urls ...`, which compares the local `metadata.sqlite` hashes with the narinfo-equivalent info documents and reports differing files. Add `ruix build --check`, which rebuilds into a temporary path and compares.
2. **The R4 reproducibility gate is manual.** `reproduce-r4.yml` is dispatch-only, and a person compares two `record-r4` artifacts.
   - Severity: security/correctness.
   - Effort: S.
   - Design: the per-step bootstrap makes this costly (6-hour jobs), but the runs are bit-identical and recorded.
   - Follow-up: commit `docs/phase7-records/r4/gate/outputs.txt` as the reference and pass `RUIX_REFERENCE_OUTPUTS` in `reproduce-r4.yml`, as `reproduce.yml` does. Add a quarterly cron.
3. **Only x86 is bootstrapped.**
   - Severity: user-facing feature.
   - Effort: L.
   - Design: hurt. live-bootstrap supports only x86 past Mes, and the IA32-emulation requirement (phase7-bootstrap.md:614-616) ties rebuilds to x86_64 kernels.
   - Follow-up: see section 4.
4. **Orchestrator trust is large.** The fetcher, unpacker, staging and publication run in the host-built `ruix`.
   - Severity: security/correctness.
   - Effort: M.
   - Design: helps and hurts. No Guile or tar seed is needed, but more host code sits on the trust path.
   - Follow-up: the R5 note's "optionally cross-check the stage0 steps with a second, independent orchestrator" (phase7-bootstrap.md:635, R5 risks column). For example, rebuild stage0 through Mes with the stage0 tools alone, or under Guix's stage0-posix, and compare outputs.

---

## 2. Package definitions, build systems and package coverage

### Guix

- **`<package>` record** (GUIX/guix/packages.scm:614-660):
  - `name`, `version`, `source` (an `<origin>`) and `build-system`;
  - `arguments`;
  - `inputs`, `propagated-inputs` and `native-inputs` (:625-631);
  - `outputs`, a list of strings for multiple outputs (:635);
  - `native-search-paths` and `search-paths` (:642-643);
  - `replacement` for grafts (:647);
  - `supported-systems` (:657);
  - `properties`, an alist (:660);
  - `synopsis`, `description`, `license`, `home-page` and the source location (:650-666).
- **`<origin>`** (packages.scm:318-341) has `uri`, `method`, `hash`, `file-name`, `patches`, `snippet` (source edits applied before the patched origin is hashed), `patch-flags` and `modules`. `package-patched-vulnerabilities` infers fixed CVEs from patch file names (packages.scm:947-949).
- **Build systems.** There are 50 files in GUIX/guix/build-system/ (49 at v1.5.0). The main ones are `gnu`, `trivial`, `cmake`, `meson`, `cargo`, `go`, `pyproject`, `python`, `perl`, `ruby`, `node`, `haskell`, `emacs`, `r`, `qt`, `glib-or-gtk`, `linux-module`, `ocaml`, `dune`, `zig`, `copy` and `texlive`.
  - gnu-build-system's `%standard-phases` (GUIX/guix/build/gnu-build-system.scm:934-952) are: `set-SOURCE-DATE-EPOCH`, `set-paths`, `install-locale`, `unpack`, `bootstrap`, `patch-usr-bin-file`, `patch-source-shebangs`, `configure`, `patch-generated-file-shebangs`, `build`, `check`, `install`, `patch-shebangs`, `strip`, `validate-runpath`, `validate-documentation-location`, `delete-info-dir-file`, `patch-dot-desktop-files`, `make-dynamic-linker-cache`, `install-license-files`, `reset-gzip-timestamps` and `compress-documentation`.
  - Packages edit the phases with `modify-phases`.
- **Package transformations.** `%transformations` (GUIX/guix/transformations.scm:1091-1110) has `with-source`, `with-input`, `with-graft`, `with-branch`, `with-commit`, `with-git-url`, `with-c-toolchain`, `tune`, `amd-gpu`, `with-debug-info`, `without-tests`, `with-configure-flag`, `with-patch`, `with-latest` and `with-version`. The underlying procedures are `package-input-rewriting` (packages.scm:1639), `package-mapping` (:1578) and `package-with-c-toolchain` (:1233).
- **Manifests.** `<manifest-entry>` has `output`, `search-paths` and `properties` (GUIX/guix/profiles.scm:216-230). `specifications->manifest` takes specs such as `"guile:debug"` (GUIX/gnu/packages.scm:604-606). `guix package -m` is at GUIX/guix/scripts/package.scm:567.
- **Discovery.** `guix package --search` (package.scm:641) and `--show` (package.scm:656), plus the `guix search` and `guix show` scripts (GUIX/guix/scripts/search.scm, show.scm).
- **Package count.**
  - 33,805 `define-public` forms in 595 files under GUIX/gnu/packages/ (30,947 at v1.5.0). That count includes a small number of non-package public definitions.
  - Rust crate sources are a further ~21,775 private `(define rust-...)` forms in gnu/packages/rust-crates.scm (for example rust-crates.scm:47).

### ruix

- **Core constructors** (RUIX/scheme/core/records.scm):
  - `(package name system recipe)` (:24);
  - `derivation` (:20-23);
  - `package-input`, `seed-input` and `derivation-input` (:9-13);
  - `ordinary-output` and `fixed-output` (:17-19);
  - `phase-derivation` with `build-phase` (:103-117);
  - `source` (pinned URL list, sha256, and a `"source"`/`"binary"` content kind) (:144-147);
  - `unpack` (:152-155) and `graft` (:168);
  - `generated-file` (:91);
  - `include-text`, a loader form that reads a file next to the recipe (records.scm:140; RUIX/crates/evaluator/src/language.rs:17-20).

  The `package` record has no version, license, synopsis, description, home-page, propagated-inputs, native and target input split, search-paths, supported-systems or properties.
- **"Build systems" are Steel helper functions plus shared shell scripts.**
  - `system-step` (RUIX/scheme/lib/system-x86_64.scm:35-43);
  - `x86-package` / `x86-step` (RUIX/scheme/lib/tools-x86_64.scm:49-69);
  - `cross-step` (RUIX/scheme/lib/cross-x86_64.scm:41-45);
  - the `live-bootstrap-*-step` family (RUIX/scheme/lib/live-bootstrap.scm:90-152).

  These wrap one script with a fixed tool set. The nearest thing to gnu-build-system is `scheme/lib/bash/gnu-x86_64.sh`, which has `src_unpack`, `src_prepare`, `src_configure`, `src_compile` and `src_install`, configured through `CONFIGURE_FLAGS`, `MAKE_FLAGS` and `PREPARE` (RUIX/scheme/lib/bash/gnu-x86_64.sh:1-47). The nearest thing to cargo-build-system is `cargo-musl.sh` (`cargo_vendor`, `cargo_env`: RUIX/scheme/lib/bash/cargo-musl.sh:18, 32).
  - **No step runs a test suite.** `grep "make check|make test|cargo test|src_check"` over scheme/lib/bash and scheme/lib/kaem finds nothing.
  - There are no strip, RUNPATH-validation or shebang-patching phases as such. The builder's ELF audit covers some of RUNPATH validation (RUIX/crates/builder/src/audit.rs:252-276, 349).
- **Multiple outputs.** The IR allows an output map with several entries (RUIX/crates/evaluator/src/lib.rs:257-266, 295-316), and package inputs name an output. However, no derivation in any chain has more than one output: evaluating all 29 chain entry modules gives 2,051 derivation entries, every one with a single `out`.
- **Search paths.** None. `ruix shell` puts only `/ruix/profile/bin` first on `PATH` (RUIX/docs/profiles.md:69-71). There is no `LIBRARY_PATH`, `PKG_CONFIG_PATH`, `SSL_CERT_FILE` or similar.
- **Transformations.** None. `grep transform|with-input|with-source` over crates/ finds nothing. Variants are written as new Steel definitions.
- **Patches.** Vendored patches are `include-text`ed and passed in as `generated-file`s that the step script applies, for example `musl-patch` (RUIX/scheme/lib/cross-x86_64.scm:11-13). There is no origin-level `patches` or `snippet`, so no patched-source store item exists.
- **Manifests and discovery.** A package is `<module.scm>[:<root>]` (RUIX/docs/profiles.md:7-12). `ruix install` takes package arguments only (RUIX/crates/cli/src/main.rs:329). There is no manifest file option and no `search`, `show` or `graph` command: the subcommands dispatched in main.rs:560-830 have none of them.
- **Package count.**
  - Evaluating all chains gives 156 distinct derivation names, 105 excluding `-source` unpacks and checks. Those cover ~58 distinct base names, including profiles, shims and bootstrap-only tools such as mes, tcc, oyacc and gcc-4.0.4.
  - User-facing packages are roughly: musl, BusyBox, zlib, OpenSSL, OpenSSH, Linux and its headers, coreutils, uutils, Bubblewrap, libcap, e2fsprogs, mtools, NASM, Syslinux, Perl, Python, CMake, rustc/cargo, LLVM, GCC/binutils, ca-certificates, ruix and cyhm.
  - The 44 `(source "...")` declarations in scheme/lib are non-crate pins. The crate lists (ruix 282, uutils 488, cyhm 213 entries) are vendored build inputs, not packages.

### Status

| sub-feature | Guix ref | ruix ref | status | note |
|---|---|---|---|---|
| Package record with inputs and outputs | packages.scm:614-660 | records.scm:9-24 | partial | No metadata, no native/propagated split, no supported-systems |
| propagated-inputs | packages.scm:628 | none | missing | |
| Multiple outputs | packages.scm:635 | evaluator lib.rs:295-316 | partial | Supported in the IR; no recipe uses it |
| native-search-paths | packages.scm:642-643; profiles.scm:226 | profiles.md:69-71 (PATH only) | missing | |
| Origins with patches and snippets | packages.scm:318-341 | cross-x86_64.scm:11-13 (patches applied by step scripts) | partial | No patched-source item; patch CVE IDs are not machine-read |
| Build-system abstraction | 50 build systems; gnu-build-system.scm:934-952 | system-step / x86-package / cross-step; gnu-x86_64.sh; cargo-musl.sh | partial | Shell-script templates; no phase list to edit, no check phase |
| Test suites run during builds | `check` phase (gnu-build-system.scm:944) | none | missing | |
| Package transformations | transformations.scm:1091-1110 | none | missing | |
| Declarative profile manifests | package.scm:567; gnu/packages.scm:604 | main.rs:329 | missing | |
| search, show, graph | package.scm:641, 656; scripts/graph.scm | none | missing | |
| Package coverage | ~33,800 public definitions | ~58 base names, ~25 user-facing | missing (scale) | |

### Shortfalls

1. **Builds run no test suites.**
   - Severity: security/correctness.
   - Effort: M.
   - Design: musl and static linking hurt here, because many upstream test suites assume glibc. The per-step bootstrap makes reruns slow.
   - Follow-up: add an optional `src_check` to gnu-x86_64.sh, driven by an env flag, and run `make check` for zlib, OpenSSL, OpenSSH and musl's libc-test. Allow per-package skips with a recorded reason, like Guix's `#:tests? #f`.
2. **No package metadata and no discovery.** There are no license, synopsis, home-page or version fields, and no `search` or `show`.
   - Severity: user-facing feature.
   - Effort: S-M.
   - Design: Steel's static IR helps. Metadata can be a non-hashed IR section, as `sources` URLs already are.
   - Follow-up: add an optional `(package-info name version license home-page synopsis cpe-name)` declaration, kept out of derivation identity. Then `ruix search` and `ruix show` over channel modules, which also feeds section 3's CPE matching.
3. **No build-system abstraction with editable phases, and no transformations.** Each family of packages copies a helper with a 9- or 10-argument positional signature (system-x86_64.scm:35; tools-x86_64.scm:49).
   - Severity: convenience. It becomes user-facing as coverage grows.
   - Effort: M.
   - Design: static IR helps, because transformations can be pure functions over the plan. Steel's restricted prelude (language.rs:28-77) limits how much can be done.
   - Follow-up: a keyword- or record-style `gnu-package` and `cargo-package` in Steel with named phases (configure, build, check, install). Add `--with-input` / `--with-source` rewriting of the evaluated plan in Rust.
4. **No search paths and no propagated inputs.** A profile exports only PATH.
   - Severity: user-facing feature.
   - Effort: S-M.
   - Design: static linking helps, since fewer runtime library paths are needed. CA certificates and interpreters such as Perl and Python still need variables.
   - Follow-up: declare search-path specs on packages and have `ruix shell` and profile generation write an `etc/profile`.
5. **Multiple outputs are unused**, so closures carry headers and static libraries.
   - Severity: convenience.
   - Effort: S per package.
   - Follow-up: split `musl` and `openssl` into `out` and `dev`.
6. **Coverage is ~25 user-facing packages.**
   - Severity: user-facing feature.
   - Effort: L.
   - Design: musl and static linking hurt (many packages need patches). Importers in section 3 would help.

---

## 3. Importers, updaters, lint and CVE checks

### Guix

- **Importers.** `guix import` has 21 (GUIX/guix/scripts/import.scm:63-66): composer, cpan, cran, crate, egg, elm, elpa, gem, gnu, go, hackage, hexpm, json, luanti, minetest (deprecated), npm-binary, nuget, opam, pypi, stackage and texlive. The modules are in GUIX/guix/import/ (apache, cabal, composer, cpan, cran, crate, egg, elm, elpa, gem, github, git, gnome, gnu, go, hackage, hexpm, json, kde, launchpad, luanti, minetest, npm-binary, nuget, opam, print, pypi, stackage, test, texlive, utils). Most support `--recursive`. The crate importer also takes `--lockfile` for a `Cargo.lock` (GUIX/guix/scripts/import/crate.scm:57, 78).
- **Updaters.** `guix refresh` (GUIX/guix/upstream.scm `upstream-updater` :89-93) has 28 named updaters:
  - gnu (GUIX/guix/gnu-maintenance.scm:1108), gnu-ftp (:1121), savannah (:1132), sourceforge (:1139), xorg (:1146), generic-html (:1160);
  - apache, composer, cran, bioconductor, egg, elpa, github, gnome, hexpm, kde, luanti, cpan, opam, crate, pypi, test, gem, generic-git, hackage, launchpad, stackage and texlive (guix/import/*.scm, for example crate.scm:434, pypi.scm:751, github.scm:338, git.scm:230).

  Options (GUIX/guix/scripts/refresh.scm:69-136) are `-u/--update` (it rewrites the package definition), `--select`, `--type`, `--list-updaters`, `--manifest`, `--target-version`, `--list-dependent`, `--recursive`, `--list-transitive`, `--keyring`, `--key-server`, `--gpg` and `--key-download`. Downloads are checked against the upstream OpenPGP signature (upstream.scm:316-318).
- **Lint.** 27 checkers, split into `%local-checkers` (GUIX/guix/lint.scm:2119) and `%network-dependent-checkers` (:2207), with names at lint.scm:2122-2243:
  - name, tests-true, compiler-for-target, description;
  - inputs-should-be-native, inputs-should-not-be-input, inputs-should-be-minimal, input-labels, wrapper-inputs;
  - license, optional-tests, mirror-url, source-file-name, source-unstable-tarball, misplaced-flags;
  - derivation, profile-collisions, patch-file-names, patch-headers, formatting;
  - synopsis, gnu-description, home-page, source, github-url;
  - cve, refresh, archival (Software Heritage), haskell-stackage.
- **CVE.**
  - Data: GUIX/guix/cve.scm reads the NVD JSON 2.0 yearly feeds `https://nvd.nist.gov/feeds/json/cve/2.0/nvdcve-2.0-<year>.json.gz` (cve.scm:24, 253-254) and parses CPE 2.3 names (cve.scm:84-117).
  - Lookup: `guix lint -c cve` (lint.scm:2230-2233) uses the package name and version, or the `cpe-name`, `cpe-version` and `cpe-vendor` properties (lint.scm:1627-1646).
  - Filtering: it uses the replacement package if one exists, subtracts CVEs fixed by patch file names and the `lint-hidden-cve` property, and honours `lint-hidden-cpe-vendors` (lint.scm:1651-1670).

### ruix

- **`ruix import crates <Cargo.lock> --name <list> [--origin]`** writes a Steel list of (name version sha256) for every crates.io package in a lock file (RUIX/crates/cli/src/import.rs:1-6, 70-91). Only `crates` is accepted (import.rs:74). It generates scheme/lib/ruix-crates.scm (RUIX/scheme/lib/ruix-crates.scm:1-3).
- **`ruix refresh <module.scm>...`** reports, for pinned crates.io crates only, the newest semver-compatible and newest overall release from the sparse index. "Other sources are counted as unchecked" (RUIX/crates/cli/src/refresh.rs:1-6, 63). It does not rewrite recipes and has no signature checking.
- **`ruix lint [--network] [--cve] [--cargo-lock F]`** (RUIX/crates/cli/src/lint.rs:86-87) has these checks:
  - plain `http://` URLs, as a warning (lint.rs:108-111);
  - `binary` sources, as a note (:113-115);
  - a single URL with no mirror, as a note (:116-118);
  - with `--network`, URL reachability (:133-153);
  - with `--cve`, OSV `querybatch` for crates.io crates only (lint.rs:9-12, 41-60, 159-186). Severity is classified from the OSV advisory.

  `ruix check-recipes` separately rejects literal store paths and derivation IDs (main.rs:758).
- **C packages have no automated CVE data.** The security update did "a manual check of the C packages against NVD, CISA's Known Exploited Vulnerabilities catalogue, the Debian and Alpine trackers and upstream advisories" (RUIX/docs/security-updates.md:129-131). The "Not yet" list includes CVE data for non-crate sources, updaters for non-crate sources and importers beyond crates.io (security-updates.md:236-241).

### Status

| sub-feature | Guix ref | ruix ref | status | note |
|---|---|---|---|---|
| Importers | import.scm:63-66 (21) | import.rs:74 (crates only, from Cargo.lock) | partial | Equivalent to `guix import crate --lockfile` only (crate.scm:57) |
| Recursive import of package definitions | scripts/import/*.scm | none | missing | ruix imports vendored crate lists, not packages |
| Updaters (`refresh`) | upstream.scm:89; 28 updaters | refresh.rs:1-6 (crates.io only) | partial | |
| `refresh -u` rewrites definitions | refresh.scm:69 | none | missing | |
| Upstream signature check on update | upstream.scm:316-318 | none (one manual GPG check, phase7-bootstrap.md:98-101) | missing | |
| Lint checkers | lint.scm:2119-2243 (27) | lint.rs (http, binary, mirror, network, cve) | partial | |
| CVE for C/system packages | cve.scm:253 (NVD/CPE); lint.scm:1627-1670 | none (manual; security-updates.md:129-131, 236-237) | missing | |
| CVE for crates | none (Guix's CVE check uses NVD/CPE only) | lint.rs:41-60 (OSV) | present (ruix ahead for crates) | |
| Patched-CVE accounting | packages.scm:947-949; lint.scm:1662-1670 | none | missing | |
| Source archival (Software Heritage) | lint.scm:2239 | none | missing | |

### Shortfalls

1. **No automated CVE matching for C/system packages.** OpenSSL, OpenSSH, musl, BusyBox, zlib and Linux are the packages that matter most for a server distribution.
   - Severity: security/correctness.
   - Effort: M.
   - Design: static linking hurts, because every static binary embeds musl, zlib and libcrypto, so one CVE affects many outputs. Static IR helps, since `sources` already list name and version.
   - Follow-up: add `cpe`/`osv` metadata to `source` declarations (section 2's `package-info`). Query OSV (its Debian, Alpine and `GIT` range ecosystems) or the NVD 2.0 API by CPE. Subtract CVEs listed in vendored patch headers. Report which outputs embed the vulnerable source by walking the plan's inputs.
2. **`refresh` covers crates only and does not rewrite recipes.**
   - Severity: security/correctness. The 2026-12-09 update was manual.
   - Effort: M.
   - Follow-up:
     - Add updaters for GNU FTP/mirrors (most system tarballs), GitHub releases and kernel.org.
     - Add a `--update` that rewrites the `(source name sha256 urls)` triple after fetching and verifying a detached signature against a per-package keyring.
3. **The importers do not produce package recipes.**
   - Severity: convenience.
   - Effort: M.
   - Design: the IR helps, since importers could emit `x86-package` calls.
   - Follow-up: a `ruix import crate <name>` that emits a complete `cargo-package` recipe (vendored list plus build step), and a generic tarball importer.
4. **Lint lacks the derivation, patch-file and source-archival checks.**
   - Severity: convenience.
   - Effort: S.
   - Follow-up: check that every `include-text` patch file exists and has a header naming its CVEs and origin. Add a Software Heritage or archive check for each pinned source.

---

## 4. Architectures and cross-building

### Guix

- **Supported systems.** `%supported-systems` = `%64bit-supported-systems` (x86_64-linux, mips64el-linux, aarch64-linux, powerpc64le-linux, riscv64-linux, x86_64-gnu) plus `%32bit-supported-systems` (i686-linux, armhf-linux, i586-gnu, powerpc-linux) (GUIX/guix/packages.scm:420-432). `%cuirass-supported-systems` drops mips64el and powerpc (packages.scm:438-443).
- **Platforms.** `<platform>` has target, system, linux-architecture, rust-target and glibc-dynamic-linker (GUIX/guix/platform.scm:73-81). There are 18 target triplets in GUIX/guix/platforms/*.scm, for example arm.scm:27, 35; riscv.scm:26; x86.scm:34-79 (including mingw32 and the Hurd); avr, or1k and xtensa.
- **CLI.** `--system` builds natively for another system, through qemu-binfmt or offload (GUIX/guix/scripts/build.scm:397). `--target` cross-compiles (build.scm:369), with `--list-systems` and `--list-targets` (build.scm:393, 365). Packages declare `supported-systems` (packages.scm:657).
- **Cross build systems.** `gnu-build` selects `gnu-cross-build` when a target is given (GUIX/guix/build-system/gnu.scm:315-322, 476). Twelve build systems have cross support (cargo, cmake, glib-or-gtk, go, gnu, guile, perl, meson, tree-sitter, qt, zig and trivial). Cross toolchains come from `cross-binutils`, `cross-gcc` and `cross-libc` (GUIX/gnu/packages/cross-base.scm:93, 305, 651).
- **Emulation.** `qemu-binfmt-service-type` registers QEMU user-mode emulators for foreign systems (GUIX/gnu/services/virtualization.scm:1006). `guix offload` dispatches to build machines (GUIX/guix/scripts/offload.scm).

### ruix

- **x86_64 only.**
  - One constant, `ruix-system = "x86_64-unknown-linux-gnu"`: "Store builds refuse derivations for any other platform" (RUIX/scheme/lib/platform.scm:1-3).
  - The derivation `system` field is part of the ID (RUIX/docs/contracts.md:32, 68). `Store::build` rejects any derivation whose system differs from the compile-time `RUIX_BUILD_PLATFORM` (RUIX/crates/store/src/build.rs:190-196).
  - The platform is derived from the Cargo `TARGET`, with `-linux-musl` mapped to `-linux-gnu` (RUIX/crates/store/build.rs:1-12).
  - All 2,051 evaluated derivation entries name `x86_64-unknown-linux-gnu`.
- **i386 inside x86_64.** The R2 chain runs i386 code, live-bootstrap's only supported path, labelled with the x86_64 system. It needs `CONFIG_IA32_EMULATION` on the host kernel (RUIX/docs/phase7-bootstrap.md:191-193, 612-616). There are two stage0-posix variants, AMD64 and x86 (RUIX/scheme/lib/stage0-posix.scm:69, 73).
- **Cross compilation** exists only inside the bootstrap. `cross-x86_64.scm` builds an i686 → x86_64-unknown-linux-musl GCC 10.5 and binutils 2.43.1 to reach native x86_64 (RUIX/scheme/lib/cross-x86_64.scm:1-4, 16, 41-45). This is a fixed recipe, not a target parameter.
- **No `--system` or `--target`.** The only `--target` in the CLI is `ruix deploy --target <user@host>`, an SSH host (RUIX/crates/cli/src/system.rs:448-462). There is no binfmt or QEMU-user support and no offload.
- **Plan.** aarch64 is listed as future work that "needs the bootstrap chain on that architecture first" (RUIX/docs/security-updates.md:242-243; RUIX/docs/roadmap-after-phase7.md:182, 191; RUIX/plan.md:462).

### Status

| sub-feature | Guix ref | ruix ref | status | note |
|---|---|---|---|---|
| Multiple native systems | packages.scm:420-432 | platform.scm:3; store/build.rs:190 | missing | x86_64 only |
| Platform records (triplet, linker, Rust target) | platform.scm:73-81 | none | missing | The system is a bare string |
| `--system` (emulated or offloaded native builds) | build.scm:397 | none | missing | |
| `--target` cross-builds | build.scm:369; build-system/gnu.scm:315-322 | none (cross-x86_64.scm is bootstrap-only) | missing | |
| Per-package supported-systems | packages.scm:657 | none | missing | |
| qemu-binfmt service | virtualization.scm:1006 | none | missing | |
| Build offload | scripts/offload.scm | none | missing | `ruix deploy` copies closures but does not build remotely |
| Cross toolchain construction | cross-base.scm:93-651 | cross-x86_64.scm:41-45 | partial | Fixed i686 → x86_64-musl only |

### Shortfalls

1. **x86_64 only, with no `--target`.** Homelabs commonly run aarch64 (Raspberry Pi, ARM SBCs and VPSs).
   - Severity: user-facing feature.
   - Effort: L.
   - Design: hurt by the per-step source bootstrap (live-bootstrap is x86-only past Mes) and by the compile-time platform check. Helped by musl and static linking: a cross-built static aarch64 userland needs no target loader and could reuse the cross-x86_64.scm pattern.
   - Follow-up, in two steps:
     - (a) Cross first. Add an IR `target` (or a `host` field distinct from the build `system`). Generalise `cross-step` to a parameterised `cross-toolchain target`, with GCC 13 and musl for aarch64-linux-musl from the existing x86_64 toolchain, and build the system packages, the kernel and `ruix-init` for it. This keeps the trust root at the x86 hex0 seed, which is acceptable and stated.
     - (b) Later, a native aarch64 bootstrap via stage0-posix's AArch64 kaem (which Guix already packages, commencement.scm:365-367, 390).
2. **The platform is fixed at compile time.** `env!("RUIX_BUILD_PLATFORM")` means one binary can serve only one system, so there is no `--system` and no emulation.
   - Severity: user-facing feature.
   - Effort: S-M.
   - Follow-up: replace the check with a runtime set of supported systems: the host plus binfmt-registered emulators. Add `ruix build --system`.
3. **The bootstrap needs IA32 emulation on the host kernel.** Any ruix-built kernel for a self-hosting system must keep `CONFIG_IA32_EMULATION` (phase7-bootstrap.md:614-616), and many hardened distribution kernels disable it.
   - Severity: convenience. It becomes security/correctness for the self-hosting rebuild.
   - Effort: S to document; L to remove.
   - Design: the per-step bootstrap through live-bootstrap's i386 path causes it. Guix shares the limitation (commencement.scm:466-471, 1741).
   - Follow-up: make `ruix build` check for IA32 support before R2 and fail with a clear message. Track stage0-posix's AMD64 path through Mes for a later amd64-only chain.
4. **No per-package `supported-systems`.**
   - Severity: convenience.
   - Effort: S.
   - Follow-up: add it once a second system exists.

---

## Summary of statuses

- **Bootstrap.**
  - Present, with ruix ahead: x86 full-source bootstrap; seed reporting; the live-bootstrap cross-check; no interpreter seed.
  - Present: Rust via mrustc.
  - Partial: periodic reproducibility CI.
  - Missing: `challenge`, `--check`/`--rounds`, non-x86 bootstrap.
- **Packages.**
  - Partial: package record, build-system abstraction, patches, multiple outputs (in the IR, unused).
  - Missing: propagated inputs, search paths, transformations, test suites, manifests, search/show, metadata.
  - Coverage: about 25 user-facing packages against about 33,800 in Guix.
- **Import, update, lint.**
  - Partial: crates-only import, refresh and lint.
  - Present, ahead for crates: OSV-based CVE checks.
  - Missing: CVE matching for C/system packages, recipe rewriting on update, signature-checked updates, recursive importers.
- **Architectures.** Missing: multiple systems, `--system`, `--target`, binfmt and offload. Partial: a bootstrap-only cross toolchain.

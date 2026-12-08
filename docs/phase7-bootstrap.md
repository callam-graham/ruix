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
| R2.2–R2.9 | i386 chain: GNU Mes 0.28 → TinyCC 0.9.26/0.9.27 → make, bash, coreutils … → musl 1.1.24 → binutils 2.30 → GCC 4.0.4 → GCC 4.7.4 (C++) | Done (gate record below) |
| R2.10–R2.11 | GCC 10.5 as an i686 → x86_64-musl cross compiler with binutils 2.43.1 and musl 1.2.5, then native x86_64 binutils 2.43.1 and GCC 13.4.0, the toolchain that replaces the Buildroot SDK | Done (record below) |
| R2.12 | Switch the Phase 3–6 entry points from the Buildroot SDK, BusyBox and musl-loader seeds to this toolchain, then record before/after `ruix seeds` | Built; Phase 5 QEMU gate passed with the R2-built kernel and profile; reproducibility gate passed (106 outputs bit-identical on the development host; after the getcwd pin, 107 outputs bit-identical across two independent GitHub runs; record below) |
| R3 | Perl, Python and CMake from source on the R2 toolchain; policy for pregenerated files | Done (record below) |
| R4 | Rust: mrustc 0.12.0 → rustc 1.90.0 → … → 1.98.1 | Built (2026-12-05, chain run 47478726109): mrustc 0.12.0 (with upstream fix aea331a4) → rustc 1.90.0 → run_rustc's rustc 1.90.0 → x.py 1.91.1, 1.92.0, 1.93.1, 1.94.1, 1.95.0 (LLVM 20), 1.96.1, 1.97.1, 1.98.1 (LLVM 22.1.8); rustc and cargo 1.98.1 substituted from GitHub run on the development host. Reproducibility gate passed (2026-12-08): with LTO off, three independent from-hex0 runs of `reproduce-r4.yml` (one with the source-built ruix and Bubblewrap) gave all 127 outputs bit-identical, seed closure 63 fetched sources and nothing else (record `docs/phase7-records/r4/gate/`); before record `docs/phase7-records/r4/before-cargo-hello.json` |
| R5 | ruix, `ruix-init` and Bubblewrap from source (`scheme/chains/r5.scm`) | Built on the development host (2026-12-05): static `ruix`/`ruix-init` from commit 9efb2b4 by cargo 1.98.1, static Bubblewrap 0.13.1 with libcap 2.78. The source-built ruix evaluates all 34 modules to byte-identical IR and, with the source-built bwrap, builds stage0 bit-identically; GitHub's `r5` job built both outputs bit-identically; the Phase 5 QEMU gate passed with the source-built `ruix-init` as PID 1, also with `full-core-profile` (core-profile plus uutils 0.12.0 built by cargo 1.98.1; record `docs/phase7-records/r5/qemu-gate.txt`). Fixed point reached (2026-12-08): the source-built ruix and Bubblewrap rebuilt the whole chain from hex0 to rustc 1.98.1 with the same 127 store paths and bit-identical outputs as the standard tools (`reproduce-r4.yml` run 47962092124). The Phase 5 QEMU gate passed again (2026-12-08) with the rebuilt `ruix-init` (LTO off), `full-core-profile` and the R6 image tools, all substituted from the releases |
| R6 | Image tools in the store (`scheme/chains/r6.scm`) | Done on the development host (2026-12-05): static e2fsprogs 1.47.4, mtools 4.0.50, NASM 3.01 and Syslinux 6.03 (BIOS, Buildroot's 24 patches, prebuilt binaries deleted) on the R2 toolchain, in `image-tools-profile`; `ruix image --tools` and `ruix image select --tools` use it, and ruix writes the initramfs itself. The Phase 5 QEMU gate passed with it, the source-built `ruix-init` and `full-core-profile`; seed closure 53 fetched source archives (`docs/phase7-records/r6/`). Remaining host dependency: `/bin/sh` for the Syslinux installer's `system()` |
| R1 | Remaining host-copied seeds and `ruix-*-build` helpers | Done (2026-12-08): the SDK-era entry points that held them (`bootstrap/prepare-*.sh`, `bootstrap/examples/`, `scheme/packages/`, `seed-manifest.toml`) are retired, since R2–R6 rebuild everything they produced from source; the Phase 5 QEMU gate passes with every input substituted from the chain and no seed imports (the setgroups shim comes from its verified output), its store holding no seeds at all (record `docs/phase7-records/r1/`) |

Phase 7 is complete. This host no longer had the Buildroot-era Phase 6
store, so the R2 chain was built from the stage0 seed upward instead of
replacing seeds inside the Phase 6 closure; R1 then retired the Phase 3–6
entry points (in git history up to commit 74618ea). The chains also cover
Phase 6's remaining work (Rust and Cargo, binutils and GCC, the support
tools) from source.

## R1 record (2026-12-08)

- **Work list.** The `host-system` and `local-file` seeds (host make, mawk,
  the glibc loader and library bundles, CRT objects, perl-seed, the
  bison/flex `.deb`s, Alpine libelf and the `ruix-*-build` helpers) existed
  only in the SDK-era entry points: `bootstrap/prepare-*.sh` imported them
  for `bootstrap/examples/` and `scheme/packages/`. Their outputs (musl,
  BusyBox, zlib, OpenSSL, OpenSSH, the kernel, the profiles, binutils, GCC,
  Rust, uutils, the image tools) are all built from source by R2–R6, so R1
  removes the entry points rather than porting them. The three IR v4
  recipes the evaluator tests use moved to `tests/fixtures/recipes/`;
  `check-recipes` no longer has a legacy exemption.
- **The gate's own seed import.** `bootstrap/test-qemu-boot.sh` registered
  the setgroups shim with `ruix import-seed` (a `local-file` seed).
  `ruix image --ssh-shim` now also takes a file inside a registered output,
  verifying the output against its recorded content hash, so the gate uses
  the chain's `setgroups-shim` output directly.
- **After.** `docs/phase7-records/r1/after-{r2-system,r5,r6}.json` are
  `ruix seeds --json` for the R2.12, R5 and R6 entries: no `host-system` or
  `local-file` seeds and no external inputs; all 57, 749 and 53 seeds are
  pinned `source` declarations of their plans (shown as `unregistered`
  because that store was filled from substitutes and never downloaded
  them; stores that fetch them record `fetched`, as in
  `docs/phase7-records/r4/gate/seeds.json`).
- **Gate.** The Phase 5 QEMU gate passed with every input from the chain
  (`docs/phase7-records/r1/qemu-gate.txt`); its assembled store's inventory
  is empty.
- **Remaining trust, stated explicitly:** the stage0 hex0 and kaem seed
  bytes inside the pinned stage0-posix source archive; upstream source
  archives pinned by SHA-256; the first orchestrator binary (the
  host-built ruix, cross-checked by the R5 fixed point) with the host
  kernel and Bubblewrap; the host `/bin/sh` the Syslinux installer calls
  during image assembly; the demo-only setgroups shim (built from
  `bootstrap/setgroups-shim.c`); and CPU, firmware and QEMU/SeaBIOS.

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

## R2.2–R2.9 gate record: hex0 to GCC 4.7.4 (2026-11-28)

`ruix build scheme/chains/r2.scm` builds 74 derivations from the stage0
seed and 34 pinned upstream source archives, with no host tools, shell,
loader or library in any sandbox. The chain follows
[live-bootstrap](https://github.com/fosslinux/live-bootstrap), pinned at
commit `a49273cb` as a source archive (`scheme/lib/live-bootstrap.scm`):
its step directories (makefiles, patches, helper sources) are build inputs,
and its scripts are adapted into `scheme/lib/kaem/` and `scheme/lib/bash/`,
each with a header listing the ruix changes.

| Step | Library / entry | Built by | Result |
|---|---|---|---|
| R2.2 | `mes.scm` | stage0 M2-Planet, then MesCC | GNU Mes 0.28 + Mes C library, i386 and x86_64 |
| R2.3 | `tcc.scm` | MesCC → tcc-boot0..2 | TinyCC 0.9.26 (Mes fork), then 0.9.27 |
| R2.4 | `kaem-tools.scm` | kaem + tcc-0.9.27 | make 3.82, patch 2.5.9, gzip 1.2.4, tar 1.12, sed 4.0.9, bzip2 1.0.8, coreutils 5.0, oyacc 6.6, bash 2.05b |
| R2.5 | `musl-boot.scm` | bash + tcc | patched tcc (Mes libc) → musl 1.1.24 ×3 and musl-linked tcc ×3 |
| R2.6 | `musl-tools.scm` | musl-linked tcc | tar, sed and bzip2 against musl, grep 2.4, gawk 3.0.4, diffutils 2.7, m4 1.4.7 |
| R2.7 | `binutils-boot.scm` | musl-linked tcc | binutils 2.30 (i686) |
| R2.8 | `gcc-boot.scm` | tcc, with binutils | musl rebuilt with `as`, tcc against it, **GCC 4.0.4** (C, i686-unknown-linux-musl) |
| R2.9 | `gcc-deps.scm`, `gcc-4.7.4.scm` | GCC 4.0.4 | findutils 4.2.33, GMP 6.2.1, MPFR 4.1.0, MPC 1.2.1, **GCC 4.7.4** (C, C++ with libstdc++) |

**Checks (all are derivations in `r2.scm`, so they rerun when anything
upstream changes):**

- *Bit-identical to live-bootstrap's own builds.* `live-bootstrap-check`
  runs stage0's `sha256sum -c` against lines copied from live-bootstrap's
  `steps/<step>/<step>.<arch>.checksums`. Matches: Mes 0.28 for x86 and
  amd64 (12 files each: `mes-m2`, crt1, `libc.a`, `libc+tcc.a`,
  `libmescc.a` and their assembly, the hex2 link files); the Mes C library
  rebuilt by tcc-0.9.26 (5 files: crt objects, `libc.a`, `libgetopt.a`,
  `libtcc1.a`); patch, gzip, tar, sed, oyacc (2 files), bash and 60 of the
  61 coreutils programs; and `simple-patch`. Files that embed their own
  install paths are excluded and named in the recipes: `mescc.scm`, the tcc
  and make binaries, bzip2 (debug-info header paths), coreutils' `printf`.
  These matches are evidence that the chain reproduces an independent
  project's results, not just its own.
- *Functional.* `gcc-4.0.4-boot-check` compiles and statically links a C
  program (qsort, 64-bit integers, floating point) with the new GCC, as and
  ld against musl; it runs and its transcript is verified by hash.
  `gcc-4.7.4-check` does the same for a C++ program (strings, containers,
  algorithms, exceptions, iostreams) with g++ and libstdc++. A wrong
  expected hash fails the build and registers nothing (checked with a
  deliberately wrong `live-bootstrap-check`).
- *Reproducibility.* `TMPDIR=~/ruix-tmp RUIX_REFERENCE_STORE=~/ruix-dev
  bootstrap/test-source-chain.sh scheme/chains/r2.scm
  docs/phase7-records/r2-gcc-13.4.0` rebuilt all 74 derivations (through
  GCC 13.4.0, see R2.10–R2.11 below) in a fresh store, with build trees on
  ext4, in 17087 s; every output was bit-identical to the development
  store's, whose GCC 4.7.4 was built on tmpfs. The seed closure is 34
  `fetched` source archives, no host-provided bytes and no external inputs.
  Records: [`phase7-records/r2-gcc-13.4.0/`](phase7-records/r2-gcc-13.4.0/)
  (`seeds.json`, `inventory.json`, `outputs.txt`). Earlier gate runs found
  two problems, both fixed: binutils 2.30 was not reproducible because the
  kaem-built tar uses the Mes C library, whose `utime()` is a stub, so
  extracted files carried extraction times and make's decision to install
  pregenerated info and man pages varied. A musl-linked tar 1.12 (`tar-1.12-musl`) fixed it.
  A later gate, with build trees on ext4 instead of tmpfs, found GCC 4.7.4
  (and so the GCC 10.5 it builds) not reproducible: GCC 4.7.4's libtool
  merges libstdc++'s convenience libraries in `find` order, which is
  directory order and differs between filesystems. The step now adds the
  `| sort` that later libtools have (GCC 10 and 13 already sort).
- *Seed closure.* `crates/cli/tests/phase7_r2.rs` checks that every R2
  entry evaluates identically under different ambient environments, that
  every seed is a pinned `source` archive with a URL, that no derivation
  has network access, and that no seed closure has external inputs.

**Decisions and departures:**

- **i386 first.** live-bootstrap's `rootfs.py` states that only x86 is
  supported; its tcc-0.9.27 and later steps are i386-only and it publishes
  no amd64 checksums past Mes. R2 therefore builds the C bootstrap as i386
  code on the x86_64 host, as Guix also does for its early x86_64 stages,
  and crosses to x86_64 at the GCC stage (R2.9+). The x86_64 Mes is kept as
  a cross-check because it matches live-bootstrap's amd64 checksums.
- **One store output per package.** live-bootstrap installs everything into
  one `/usr`. Here each step is its own output: later steps list earlier
  ones as `tools` (PATH), and compilers name their C library's store paths
  (`CONFIG_TCC_*`, `C_INCLUDE_PATH`, `LIBRARY_PATH`). Sandboxes mount only
  declared inputs, not their reference closures, so a compiler's runtime
  (for example `mes-x86` for tcc's built-in headers) is declared alongside
  it. This made three live-bootstrap assumptions explicit: tcc-0.9.27 also
  builds `libgetopt.a` into its own lib dir; the tcc passes name musl's
  output and their own `lib/tcc`; GCC 4.0.4 and 4.7.4 take `config.sub`
  from binutils 2.30 because theirs predate `*-linux-musl`.
- **Tools that this chain has later than live-bootstrap.** live-bootstrap
  has coreutils 9.4 (with `env`) and bison before GCC 4.7.4; this chain
  does not, so configure-cache answers stand in where a probe needs them:
  automake's dependency-style probe (`am_cv_*_dependencies_compiler_type=
  gcc3`), and the two answers GCC 4.7.4's musl patch adds to
  `configure.ac` (`gcc_cv_libc_provides_ssp=yes`,
  `gcc_cv_target_dl_iterate_phdr=yes`). findutils is built for libtool,
  which needs `find` to merge libstdc++'s convenience libraries (without
  it, libstdc++.a silently came out with 8 of 124 objects). The tcc-built
  tools keep live-bootstrap's Mes C library limits; tar was rebuilt against
  musl, patched to not restore archive owners (the sandbox runs as uid 0
  in a user namespace and tar 1.12 has no `--no-same-owner`).
- **Pregenerated files (R3 policy input).** live-bootstrap regenerates
  every autotools, bison, flex, perl and texinfo output, which needs its
  long perl/autoconf/automake chain. R2 uses the release tarballs' files
  instead, so they are trusted as shipped: gawk's `awktab.c`; binutils'
  configure scripts, parsers, lexers, opcode tables and bfd headers (its
  live-bootstrap patches only touch generator inputs and are skipped); GCC
  4.0.4's configure scripts, `c-parse.c`, `gengtype-{yacc,lex}.c`,
  `ucnid.h`, `plural.c` and `fixincl.x`; the configure scripts and
  Makefile.in files of GMP, MPFR, MPC and findutils (MPFR's
  `RedInvLog2Table` *is* regenerated, as upstream does); GCC 4.7.4's
  configure scripts, `cfns.h`, `gengtype-lex.c`, `plural.c` and
  `decDPD.h`. bash's `y.tab.c` *is* regenerated
  (by oyacc), as upstream does. R3 decides whether to replay the
  regeneration chain.
- **The bash-era driver** (`scheme/lib/bash/build.sh`) sources
  live-bootstrap's `helpers.sh` for its default stage functions but has no
  package repository, fakeroot, stripping or checksum stage; bash is
  mounted as `/bin/sh` for `#!/bin/sh` scripts (an existing allowed
  runtime mount).
- **Front end.** Build scripts are ordinary files read by the new
  `include-text` form ([IR v5](ir-v5.md)); the IR is unchanged.

## R2.10–R2.11 record: to x86_64 (2026-11-28)

`scheme/lib/cross-x86_64.scm` leaves the i686 chain; `ruix build
scheme/chains/r2.scm` now builds all 74 derivations from the hex0 seed to
GCC 13.4.0, and the reproducibility gate above covers them.

| Step | Entry | Built by | Result |
|---|---|---|---|
| R2.10 | `cross-x86_64.scm` | GCC 4.7.4 (i686) | binutils 2.43.1 (i686 → x86_64), musl 1.2.5 headers, GCC 10.5 stage 1 (C, libgcc), musl 1.2.5 for x86_64 (static and shared), **GCC 10.5 cross** (C, C++, libstdc++) |
| R2.11 | `native-x86_64.scm` | GCC 10.5 cross | static-only musl 1.2.5, native x86_64 binutils 2.43.1 and **GCC 13.4.0**, all static programs |

- binutils 2.43.1, GCC 13.4.0, GMP 6.3.0, MPFR 4.1.1, MPC 1.3.1 and musl
  1.2.5 are the versions Phase 6 pinned from the Buildroot SDK's sources;
  the GCC 13 step follows Phase 6's configuration (in-tree GMP/MPFR/MPC, C
  and C++, musl as a sysroot with headers in `/include`). The Phase 6 store
  is not on this host, so its outputs could not be compared byte for byte;
  that comparison remains open.
- **Cross, then native by running x86_64 code.** GCC 10.5 is configured
  build = host = i686, target = x86_64. Its static x86_64 output runs on
  the x86_64 host kernel, so the GCC 13 build is configured as native
  (build = host = target = x86_64) and its generator programs are built
  and run the same way; no i686 GCC 10 is needed (live-bootstrap builds
  one, then GCC 15, natively on i686).
- The i686 host compiler gets its musl through compiler flags
  (`-idirafter`, `-B`, `-L`), not `C_INCLUDE_PATH`/`LIBRARY_PATH`, which
  the new cross compiler would also read. Cross compilers name their
  assembler and linker by absolute store path (`--with-as`, `--with-ld`).
- **Static host tools.** libtool drops `-static` link flags, so the native
  binutils and GCC 13 are compiled against a static-only musl
  (`musl-1.2.5-x86_64-static`) as their sysroot; the GCC 13 they produce
  keeps the full musl (with `libc.so`) as its target sysroot. GCC 13's
  target-library configure scripts run dynamically linked test programs,
  so that step mounts musl's `libc.so` at `/lib/ld-musl-x86_64.so.1` (an
  existing allowed runtime mount). libstdc++'s makefiles write stamp files
  with `date`, which this chain lacks; a shim printing the epoch stands in.
- These large source trees are unpacked by the orchestrator's `unpack`
  builtin and copied into the build tree. The builtin gives every file the
  same mtime, so make never regenerates a shipped generated file (an R3
  exception, as above); GCC 10.5 applies live-bootstrap's three
  non-autotools patches.
- **Checks.** `gcc-10.5.0-cross-check` and `gcc-13.4.0-check` compile a
  static x86_64 C++ program (strings, containers, exceptions, iostreams),
  run it on this host and verify its transcript. GCC 13's own `gcc`,
  `cc1` and `cc1plus` are static x86_64 executables (`gcc (GCC) 13.4.0`).
- Build times on this host (two cores, `-j1`, store publication is
  fsync-bound on this disk): the GCC 10.5 cross chain 57 min, native
  binutils and GCC 13.4.0 about 35 min; publishing each unpacked GCC
  source tree takes several minutes.

## R2.12 record: the system on the R2 toolchain (2026-12-01)

`ruix build scheme/chains/r2-system.scm` (106 derivations, 57 pinned
source archives) builds, from the hex0 seed, what the Phase 3–5 system
took from the Buildroot SDK, the BusyBox and musl-loader seeds, host make,
the host Perl seed, Debian bison/flex packages and Alpine libelf/libcrypto
packages. Per-step entries: `tools-x86_64.scm`, `system-x86_64.scm`,
`linux-x86_64.scm`.

| Step | Library | Result |
|---|---|---|
| Build tools | `scheme/lib/tools-x86_64.scm` | Static x86_64 make 4.4.1, bash 5.2.15, coreutils 9.4, sed 4.8, grep 3.12, gawk 5.3.0, diffutils 3.10, findutils 4.10.0, patch 2.8, tar 1.34, gzip 1.13, xz 5.6.4, bzip2 1.0.8, m4 1.4.19; then bison 3.8.2, flex 2.6.4, bc 1.08.1, Perl 5.42.0 |
| System packages | `scheme/lib/system-x86_64.scm` | Linux 6.12.73 UAPI headers; musl 1.2.5 (with its loader, and the UAPI headers in `include/`, so it is a complete sysroot); BusyBox 1.37.0 (`bootstrap/busybox/ruix.config`); zlib 1.3.2; OpenSSL 3.6.0 (static libcrypto); OpenSSH 9.9p2 with OpenSSL; `core-profile` |
| Kernel | `scheme/lib/linux-x86_64.scm` | libelf from elfutils 0.191 (static); `linux-config-6.12.73` (`x86_64_defconfig`, as in Phase 3) and `linux-6.12.73` (`bzImage`) |

- **Same versions and configurations** as the SDK-era recipes
  (`bootstrap/examples/`, `crates/source/src/bin/ruix-*-build.rs`), built
  by the native GCC 13.4.0 instead of the Buildroot cross compiler, and
  driven by scripts in `scheme/lib/bash/` instead of the Rust build helpers.
  Differences: OpenSSH links libcrypto statically (the Phase 5 profile
  carried Alpine's `libcrypto.so.3`); OpenSSL is 3.6.0 (live-bootstrap's
  pin) rather than Alpine's 3.3.7; Perl is 5.42.0 built from source rather
  than the host's Debian 5.40.1; zlib is static.
- **Build tools.** The i686 tools configure modern packages but cannot
  build BusyBox or Linux (which needs make ≥ 4.0 and bash ≥ 4.2). Each tool
  is configured by the i686 tools plus make 4.4.1, independently of the
  others, and linked statically (`gcc --sysroot` naming the static-only
  musl). make and bash run under bash 2.05b as `/bin/sh`; every later step
  runs under bash 5.2 (xz's configure rejects 2.05b as not POSIX). Versions
  follow live-bootstrap's release-tarball pins where it has them, so their
  hashes match its `sources` files; make 4.4.1, coreutils 9.4 and
  findutils 4.10.0 were checked against GNU signatures, and xz's `.tar.gz`
  (the unpack builtin reads no `.tar.bz2`) against Lasse Collin's signature
  and live-bootstrap's `.tar.bz2` tree.
- **Fixes needed:** bash 5.2 as in live-bootstrap (empty `strtoimax.c`,
  fixed `PIPESIZE`, `/dev/fd` answers); `FORCE_UNSAFE_CONFIGURE` for tar
  and coreutils (sandbox builds run as uid 0 in their user namespace);
  `tar --no-same-owner` for tarballs with non-root owners; Perl's
  `config.over` pins `uname`, host and date answers, and `-Dcc` carries the
  sysroot; elfutils' configure gets `none required` answers for argp, fts
  and obstack (musl lacks them; libelf doesn't use them) and only
  `libelf.a` is built; kernel host programs link statically against the
  system musl (they need UAPI headers), and a `pkg-config` shim answers for
  libelf and libcrypto.
- **Profile without a helper.** `core-profile` is the Phase 5 image's
  profile (BusyBox as `bin/busybox`, `bin/sh`, `bin/ip`; the musl loader;
  `ssh`, `ssh-keygen`, `sshd`, `sshd-session`) assembled by staging
  `symlink` operations and copied out with coreutils `cp`, instead of the
  `ruix-profile` helper. The uutils entries wait for a source-built Rust
  (R4). In a sandbox with only the store and the musl loader, BusyBox runs
  and `sshd -V` reports `OpenSSH_9.9p2, OpenSSL 3.6.0`.
- **Engine fix.** The output audit recreates a profile's `bin`/`lib`
  links inside its runtime view; a profile that also declares the musl
  loader as a runtime mount (needed for its input audit) failed with
  `EEXIST`. The declared mount now takes precedence
  (`profile_links_may_coincide_with_runtime_mounts_in_the_output_audit`).
- **Seed closure before and after.** `ruix seeds` for the SDK-era
  entries (`docs/phase7-records/r2.12-system/before-*.json`):
  `full-core-profile.scm` has 32 seeds and `linux-kernel.scm` 13, among
  them the Buildroot SDK, BusyBox, musl loader, GNU loader and libraries,
  host make, the Perl seed, kernel host tools and Alpine ELF packages, and
  the Rust build helpers. `r2-system.scm`'s closure is fetched source
  archives only (`after-r2-system.json`).
- **Phase 5 QEMU gate passed (2026-12-02)** with the R2-built kernel,
  BusyBox (initramfs), core profile and setgroups shim (now the
  `setgroups-shim` derivation, compiled by GCC 13.4.0, rather than a
  host-compiled seed): two generations, host SSH into each, `ruix image
  select` rollback, and the mutable-data fixture surviving it
  (`docs/phase7-records/r2.12-system/qemu-gate.txt`; TCG, no KVM). PID 1
  (`ruix-init`) is still built by the host Rust toolchain (R4/R5). Getting
  there fixed three problems that had nothing to do with R2:
  `ruix image` staged directories under the caller's umask, so on a host
  with umask 002 `/etc/ruix/ssh` was group-writable and sshd's StrictModes
  refused the key (directories are now normalized, see
  `staged_directory_modes_do_not_depend_on_the_umask`); the gate script
  looked for `ruix-init: services started`, which `ruix-init` has printed as
  `ruix-init: N services started` since before the last run; and debugfs
  refused the hard-stopped root filesystem's stale bitmaps, so the final
  reads use `debugfs -c`.
- **Reproducibility.** `bootstrap/test-source-chain.sh` rebuilt
  `r2-system.scm` from hex0 in a fresh store against the dev store
  (`RUIX_REFERENCE_STORE`): all 106 outputs bit-identical, seed closure 57
  fetched source archives with no external inputs
  (`docs/phase7-records/r2.12-system/gate/`, finished 2026-12-02). The run
  evaluated the module before `setgroups-shim` was added, so the shim is
  not yet covered.
- **Cross-machine check (2026-12-02): failed, fixed.** On GitHub's runners
  (`chain.yml`), 101 of the 106 recorded outputs matched; coreutils,
  findutils, tar, m4 and bison did not. Their binaries gained gnulib's
  replacement `getcwd` (`rpl_getcwd`) there: gnulib's `getcwd` probes build
  very deep directory trees, so their result depends on the build host's
  filesystem. `scheme/lib/bash/gnu-x86_64.sh` now pins
  `gl_cv_func_getcwd_path_max` and `gl_cv_func_getcwd_succeeds_beyond_4k`
  to musl's `getcwd`. This changes every derivation from the x86_64 tools
  on, so `gate/outputs.txt` describes the earlier recipes until it is
  regenerated and checked on a second machine. The new record is made by
  two independent from-hex0 GitHub runs: `reproduce.yml` dispatched with
  `record` writes `outputs.txt` (`RUIX_RECORD_ONLY=1`), and a second
  dispatch without it verifies the committed record. Both runs use the
  same kind of hardware, so a build on the development host
  (`RUIX_REFERENCE_OUTPUTS`, about three hours from the x86_64 tools on)
  is repeated periodically, and at least once before ruix is put into use.
  `gate/` now holds the record of `reproduce.yml` run 47029186769
  (2026-12-03): 107 outputs (the earlier 106 and `setgroups-shim`, added
  to R2.12 for the QEMU gate), 57 fetched source archives; the 78 outputs
  before the x86_64 tools kept their hashes. **Verified:** run 47158043557,
  a second independent from-hex0 build, reproduced all 107 outputs
  bit-identically. Not yet repeated on the development host.
- **Not possible.** Comparison with the SDK-built outputs needed the Phase 6
  store, which is not on this host; Phase 6 was closed as superseded
  (`plan.md`, 2026-12-08). The full core profile's uutils wait for
  R4.

## R3 record: Perl, Python and CMake (2026-12-02)

`ruix build scheme/chains/r3.scm` (52 fetched source archives, nothing
host-provided: `docs/phase7-records/r3/seeds.json`) builds the three
interpreter and build-system seeds the Phase 6 Rust recipe used:

| Seed replaced | Now | Notes |
|---|---|---|
| Host Perl (Debian perl-base 5.40.1 copied with `prepare-perl-seed.sh`) | Perl 5.42.0 (`scheme/lib/tools-x86_64.scm`, R2.12) | Static, no dynamic loading; `config.over` pins host answers |
| python-build-standalone CPython 3.13.9 (GNU, plus a host `libutil.so.1`) | Python 3.13.9 (`scheme/lib/python-cmake.scm`) | Static; every stdlib extension module built in (`Modules/Setup.stdlib` `*shared*` → `*static*`), with zlib, bz2 and lzma; no ssl, sqlite3, ctypes or readline. `sys.version` dates the build 1970-01-01 |
| (host CMake, needed for LLVM) | CMake 3.31.10 | Static, own bootstrap script, bundled third-party libraries, no OpenSSL; compiled against the system musl for its Linux UAPI headers |

Python's tarball was checked against Thomas Wouters' signing key and
CMake's against Brad King's signed SHA-256 list.

### Policy for pregenerated files

Release tarballs ship files produced by tools the chain does not run:
autoconf `configure` scripts and `Makefile.in`, bison/yacc parsers, flex
scanners, generated tables (Perl's `regen` outputs, Python's parser, frozen modules and `Include/internal` headers, GCC's
`fixincl.x` …), man pages and info files. live-bootstrap regenerates
nearly all of them, which takes its long autotools, Perl and Python
chains. ruix's policy for now:

1. **A pregenerated file is part of the pinned source.** It is trusted to
   the same degree as the tarball's hand-written code: same hash pin, same
   upstream release signature where there is one. The R2–R4 chains use
   them as shipped.
2. **Make must not silently regenerate them.** The orchestrator's unpack
   builtin gives every file the same mtime, so make never sees a
   generator input as newer than its output; archives unpacked inside a
   build keep the tarball's own mtimes. A step that regenerates on purpose
   says so in its script (bash's `y.tab.c` by oyacc in R2; MPFR's
   `RedInvLog2Table`).
3. **Exceptions are listed per package** in this document (R2 list above;
   this section for R3) so that a future regeneration pass knows its scope.
4. **Regeneration is a later hardening step, not an R3 gate.** Replaying
   live-bootstrap's autotools/Perl/Python chains inside ruix would remove
   these files from the trust base; it is recorded as future work rather
   than a prerequisite for R4–R6.

R3 exceptions: Perl's `Configure`, `config_h.SH` and `regen` outputs
(`embed.h`, `proto.h`, `perly.*`, `regcharclass.h`, `uni_keywords.h` …;
its Unicode tables are regenerated by the build's own `mktables`); Python's `configure`, `Parser/parser.c`,
`Python/Python-ast.c`, `Include/internal/pycore_*` generated headers,
`Lib/re/_casefix.py`, `Objects/unicodetype_db.h` and `Modules/unicodedata_db.h`;
CMake's bundled third-party sources as shipped.

## R6 notes

- `scheme/lib/image-tools.scm`: e2fsprogs (only `mke2fs` and `debugfs`,
  its own libuuid/libblkid), mtools (one multicall binary), NASM and
  Syslinux 6.03, static against the system musl. e2fsprogs' and
  Syslinux's hashes match kernel.org's published ones, mtools verifies
  against its GNU signature, NASM publishes no checksum.
- Syslinux: the release archive ships prebuilt `bios/`, `efi32/` and
  `efi64/` trees, deleted before building. Buildroot's 24 patches
  (`scheme/lib/bash/syslinux-6.03-buildroot.patch`, Buildroot commit
  531a39d2) fix it for current toolchains (single PT_LOAD segment for
  binutils ≥ 2.31, `.note.gnu.property`, duplicate symbols, the strlen
  builtin). Only what the image needs is built (`codepage com32 lzo core
  mbr libinstaller`, and of com32 `tools lib elflink/ldlinux gpllib
  libutil`: cmenu needs Python 2); its Makefile's `/bin/pwd` becomes
  `pwd`; build helpers and the mtools installer are static. `make bios`
  must be given no other goal.
- `ruix image --tools <image-tools-profile>` resolves the profile's
  `/ruix/store` links through `--store` (so a profile works from a store
  kept anywhere) and links the tools into a scratch `bin/`, the
  installer's `PATH`: Syslinux's mtools installer runs `mattrib` and
  `mcopy` through `system()`/`popen()`, so the host's `/bin/sh` is still
  used. The initramfs is a sorted newc archive written by ruix (owner 0:0,
  mtime 0, gzip by flate2), no host `find`/`sort`/`cpio`/`gzip`.
- `bootstrap/test-qemu-boot.sh` takes `RUIX_IMAGE_TOOLS` (and
  `RUIX_QEMU_INIT`).

## R5 notes (in progress)

- `scheme/lib/ruix-self.scm` pins a ruix commit's GitHub archive; like
  Guix's own package, the pin trails the recipes (update the commit, its
  hash and `scheme/lib/ruix-crates.scm` together:
  `git show <commit>:Cargo.lock | bootstrap/gen-crate-sources.py ruix-crates "…"`). Each
  crate is its own pinned crates.io source (Cargo.lock's checksum is the
  `.crate` archive's SHA-256); the build unpacks them into a cargo
  directory source and builds offline with `--locked`.
- `ruix` and `ruix-init` are static (`+crt-static`, and
  `relocation-model=static`: the system musl's `libc.a` is not
  position-independent, so static-pie fails to link). Build scripts and
  proc macros stay dynamic.
- A ruix built for `x86_64-unknown-linux-musl` names its build platform
  `x86_64-unknown-linux-gnu`, the frozen IR's name for x86_64 Linux:
  sandboxed builds never use the orchestrator's C library.
- uutils coreutils 0.12.0 (`scheme/lib/uutils.scm`, feature `echo` as in
  Phase 3–6) uses the same scheme: its crate pinned by crates.io's
  checksum, its 488 dependencies from its own Cargo.lock
  (`scheme/lib/uutils-crates.scm`). `full-core-profile` is core-profile
  plus `bin/coreutils` and `bin/echo`; core-profile itself stays in R2.12
  (its IR is unchanged by factoring it into `system-profile`). The shared
  cargo setup is `scheme/lib/bash/cargo-musl.sh`.
- Bubblewrap is compiled without meson: its meson.build generates only a
  `config.h` holding `PACKAGE_STRING` (SELinux off). libcap is built as
  `libcap.a` only, without gperf.
- Fixed point: `bootstrap/test-source-chain.sh` takes `RUIX` and
  `RUIX_BWRAP`; `reproduce-r4.yml` with `source_tools` rebuilds the whole
  chain with the source-built pair (substituted from every
  `substitutes-*` release, since each holds only outputs no other release
  has), to be compared with the ordinary runs' records.
- Fixed point (2026-12-08): `reproduce-r4.yml` run 47962092124 built from
  hex0 to rustc 1.98.1 with the source-built ruix (`ab44k7zx…-ruix-out`,
  content `ba38a4d5…`, LTO off) and Bubblewrap (`pnftcnqa…`, content
  `b05d6a42…`) as builder and sandbox. Its 127 outputs, store paths and
  seed closure equal those of the standard-tools runs 47612312730 and
  47927427047 (`docs/phase7-records/r4/gate/`).

## R4 notes

- mrustc 0.12.0 (`scheme/lib/rust-bootstrap.scm`) is built statically and
  installed as its whole source tree, since the rustc build runs its
  makefiles, patches and build-script overrides.
- LLVM 20 from rustc 1.90.0's `src/llvm-project` is built without its
  shared libraries (libLTO, libRemarks, libLLVM, plugins): GCC 13.4.0 here
  has only a static, non-PIC libstdc++, and rustc links the static LLVM
  libraries. The x.py builds of 1.91 and later link LLVM into
  `librustc_driver.so`, so they will need a PIC libstdc++ first.
- `rustc-1.90.0-mrustc` follows mrustc's `build-1.90.0.sh` for target
  `x86_64-unknown-linux-musl`, with the pinned `.tar.xz` source unpacked in
  place (minicargo.mk downloads nothing) and `gcc`/`g++` wrappers naming the
  system musl, for mrustc's C output and the build scripts' C/C++.
  Findings from getting it to build on GitHub:
  - the build is native (this mrustc's default target is
    `x86_64-unknown-linux-musl`): with `MRUSTC_TARGET`, minicargo looks for
    the host standard library of build scripts and proc macros in a second
    output directory;
  - `OUTDIR_SUF` must come from the environment, since minicargo.mk appends
    to it;
  - minicargo.mk's `extracted` target needs a placeholder `.tar.gz`, or it
    downloads one;
  - Rust's `unwind` crate links `libgcc_s` on musl without `crt-static`;
    the wrappers search a directory where `libgcc_s.a` is `libgcc.a`
    (mrustc passes libraries in a response file, so rewriting arguments
    does not work);
  - mrustc 0.12.0 corrupts its heap type-checking `crossbeam-epoch`; the
    recipe applies upstream fix aea331a4 (mrustc issue #388).
- From mrustc issue #388 (StageX, also musl): the mrustc-built rustc
  1.90.0 stops with "ran out of TLS keys" in `run_rustc`, since it uses
  more thread-local keys than musl's `PTHREAD_KEYS_MAX` (128); see
  rust-lang/rust#155758 and #156743. As StageX does, it is linked against
  `musl-1.2.5-keys256` (256 keys, glibc's value); only that rustc uses it.
  It is dynamically linked (with gcc-13.4.0-shared's libgcc_s and
  libstdc++), with that musl's `libc.so` as its program interpreter:
  statically linked, it could not find its sysroot (`dladdr` fails) nor
  load proc macros (no `dlopen`). Its sysroot lookup also falls back to
  the executable's path when `dladdr` fails.
- The rest of R4 follows StageX's musl bootstrap
  (codeberg.org/stagex/stagex, `packages/core/rust`), adapted from its
  clang/libc++ toolchain to GCC: `gcc-13.4.0-shared` (GCC with
  `libgcc_s.so` and `libstdc++.so`, which the dynamically linked rustc
  needs); mrustc's `run_rustc` (a standard library, then an optimised,
  dynamically linked rustc 1.90.0, with `-Ctarget-feature=-crt-static`);
  then x.py builds 1.91.1, 1.92.0, 1.93.1, 1.94.1, 1.95.0, 1.96.1, 1.97.1
  and 1.98.1, each by the previous one (`crt-static=false`, `musl-root`,
  the shared LLVM where the version accepts it).
- The x.py ladder (`rust-xpy` in `scheme/lib/rust-bootstrap.scm`, script
  `scheme/lib/bash/rustc-xpy.sh`; one entry per version,
  `scheme/chains/r4-<version>.scm`, and CI job): the eight source archives
  match rust-lang's published SHA-256 and verify against the Rust release
  signing key (checked 2026-12-05). Minimum external LLVM: 19 for 1.91.1,
  20 for 1.92.0–1.95.0, 21 for 1.96.1–1.98.1, so LLVM 20 serves up to
  1.95.0 and an LLVM 22 built once from 1.98.1's source serves the rest.
- ruix's Rust links dynamically: `x86_64-unknown-linux-musl`'s
  `crt_static_default` is flipped to false in the rustc source (as StageX
  does for its final build), so rustc links against musl's `libc.so` and
  GCC's `libgcc_s`/`libstdc++` rather than needing musl's self-contained
  start files and LLVM's `libunwind.a`. `rustc-1.90.0-run`
  (`scheme/chains/r4-run.scm`, CI job `r4-run`) builds only run_rustc's
  rustc and standard library; the mrustc-built cargo is the cargo.
- Heavy steps take their parallelism from `RUIX_BUILD_CORES`, which the
  builder sets in every sandbox at run time (the host's `RUIX_BUILD_CORES`,
  else the available parallelism) and which is not part of any
  derivation. Earlier steps keep the fixed `MAKEJOBS=-j1`, so their
  hashes are unchanged; reproducibility gates check that a step's output
  does not depend on the value.
- Reproducibility, first attempt (2026-12-05): three from-hex0 runs of
  `reproduce-r4.yml` (47530550992, 47530557385 and 47547790063, the last
  with `source_tools`) planned the same 127 store paths; 123 outputs were
  bit-identical, but 3 or 4 x.py rustc outputs differed in each pair, a
  different set each time. In `rustc-1.94.1` only `librustc_driver.so`
  differed, and only in `.symtab`/`.strtab`: 24 local symbols of one
  `rustc_resolve` codegen unit had a different `.llvm.<hash>` suffix
  (thin-local LTO's promoted-symbol name, from the module's hash;
  rust-lang/rust#126976, which Yocto avoids by disabling LTO). Code and
  data were identical, so the next rustc still reproduced. The ladder now
  sets `rust.lto = "off"` (std, the compiler) and
  `CARGO_PROFILE_RELEASE_LTO=off` (cargo), as do the cargo builds of R5
  (`cargo-musl.sh`).
- Reproducibility gate (2026-12-08), with LTO off: from-hex0 runs
  47612312730 and 47927427047 (standard ruix and host Bubblewrap) and
  47962092124 (`source_tools`) gave identical `outputs.txt` (127 outputs);
  the chain run's published content hashes for the 8 x.py rustc outputs
  and LLVM 22 match too. `docs/phase7-records/r4/gate/` holds run
  47927427047's `outputs.txt`, `seeds.json` (63 fetched, no other seeds)
  and `inventory.json` (the runs' inventories differ only in BusyBox's
  fetch URL). Along the way: `ruix build` retries transient download
  failures, and BusyBox gained the sources.buildroot.net mirror, since
  busybox.net refused GitHub's runners.

## Execution assumptions (kernel and orchestrator)

Phase 7 asks for these to be stated separately from the seed boundary.
Every build above runs under the host kernel and the trusted orchestrator:

- **Kernel:** Linux with unprivileged user, mount, PID and network
  namespaces (bubblewrap), and **IA32 emulation** (`CONFIG_IA32_EMULATION`)
  for the i386 chain. Verified on Linux 7.0.0-3-pve, x86_64. A kernel built
  by ruix for a self-hosting system must enable IA32 emulation to rebuild
  R2.
- **Orchestrator:** the host-built `ruix` binary (fetching, hashing,
  `unpack` builtin, staging operations, publication) and `/usr/bin/bwrap`.
  Both stay trusted until R5.
- **Not used:** any host shell, compiler, loader, library or tool inside a
  build. Sandboxes see only declared store inputs plus bwrap's minimal
  `/dev` and a private `/proc`.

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
   hashes. (Only the R5 comparison could be made: Phase 6 produced no Rust
   and its GCC store was lost; see the Phase 6 closing entry in `plan.md`.)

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

Stores populated before origins were recorded show their seeds as
`unrecorded`; re-fetching the pinned URLs fills in their origins without
changing any store path. A store filled only from substitutes holds no seeds,
so a module's closure lists its sources as `unregistered`.

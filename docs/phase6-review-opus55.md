# ruix review: architecture, plan audit, Rust blocker, Phase 7 plan

I only read and inspected; no files were changed. Two gaps in the evidence:
- I couldn't open the bootstrap store under `/home/hermes/ruix-bootstrap`, because it's outside the workspace. That means I didn't check any published store objects (gcc-out, binutils-out and so on) myself.
- I didn't run the workspace test suite.

One correction to the brief: the zlib slice is **zlib 1.3.2**. 1.98.1 is the Rust version.

---

## 1. Architecture assessment

### What's sound
- **The core split is right.** Steel produces canonical, versioned IR whose serialization determines derivation identity. Rust owns the store, builder, audit and garbage collection, and PID 1 runs no Steel. Fixed-output fetches are kept apart from offline builds (IR v3 vs v4).
- **Safety measures are in place:** an ELF interpreter/`DT_NEEDED` audit, reference scanning, recovery from interrupted builds, and reachability GC. This is a good base for a long bootstrap chain.
- **Runtime choices hold up.** Process-group cleanup, a separate runtime dependency graph and an atomic profile switch match the plan.

### Design debt that will hurt in Phase 7 (most serious first)

1. **Steel is used only as a literal syntax, not as a language.** `crates/evaluator/src/lib.rs:23-101` allows string literals and about 45 fixed constructor names. There's no `define`, `let`, lambda or import.
   - The result: `scheme/packages/rust.scm` is a single line of about 9,000 characters, `gcc.scm:35` repeats the BusyBox store path roughly 45 times, and package-specific helpers like `assemble-rust-sysroot` are hardcoded in `records.scm`.
   - Phase 7 means 50–100 chained derivations. Without pure functions and module imports, that won't be maintainable.
   - The determinism concern can be handled with a curated, pure Steel prelude (no time, filesystem, randomness or environment access) instead of a syntax allowlist.

2. **The dependency graph lives partly outside the recipes.**
   - `rust.scm:33-34` refers to GCC and the SDK by raw derivation ID (`derivation-input "gcc" "b4ea5d31…"`).
   - The generated `config.toml` hardcodes `/ruix/store/fptphwty…-gcc-out` and `…-sdk-tree-out`, and the staging step hardcodes `/ruix/store/bqeb…-busybox`.
   - Build order lives in about 25 `bootstrap/prepare-*.sh` scripts, so `ruix build rust.scm` on a fresh store only works after the scripts have run in the right order.
   - Nothing rejects a literal `/ruix/store/...` string that isn't backed by a declared input.
   - For Phase 7, the whole chain needs to be one graph with a single entry point, with packages referenced by name.

3. **IR changes force full rebuilds.** Every optional field added to IR v4 (staging operations, mounts, `replace-one` and so on) is part of derivation identity. Each change to the IR or a staging operation's meaning will rebuild a multi-day chain. Freeze an IR v5 before Phase 7 starts.

4. **Seeds copied from the host have no provenance beyond "same bytes as last time on this host."**
   - Examples: `/usr/bin/make`, `/usr/bin/mawk`, `/lib64/ld-linux-x86-64.so.2`, two different `/lib/x86_64-linux-gnu` bundles, the Debian CRT objects, `perl-seed`, the bison/flex `.deb`s and Alpine libelf.
   - About 20 host-built `ruix-*` helper binaries from `crates/source/src/bin/` are also imported as seeds and aren't listed in `seed-manifest.toml`.
   - Some pins have already drifted (Phase 3 entries). There's no command that lists which seeds a given derivation transitively depends on, and every Phase 7 gate needs exactly that measurement.

5. **Smaller items:**
   - Phase derivations audit their outputs (`crates/store/src/build.rs:254`), but their inputs and builders aren't audited before running. Only the single-invocation path does that (`crates/builder/src/lib.rs:444-449`). This contradicts `docs/phase6-selfhost.md:16`.
   - `ruix image` runs host `mke2fs`, `mtools`, `syslinux` and `debugfs` (`crates/cli/src/main.rs:264-330`). These are trusted tools sitting outside the store.
   - Workarounds for the unprivileged sandbox ship inside the VM image: the setgroups `LD_PRELOAD` shim and the privilege-separation user mapped to uid 0.
   - Every recipe is labelled with the system `x86_64-unknown-linux-gnu`, even ones that build and run musl binaries. Changing libc during Phase 7 needs real build/host/target fields in the IR.

---

## 2. Audit of plan.md §8

| Claim | What I found | Verdict |
|---|---|---|
| **Phase 4 gate** (PID 1 grandchild reaping, bounded restarts, GC of two retained generations) | `bootstrap/test-pid1-supervisor.sh:26,47-59` checks GaveUp and that the grandchild's `/proc` entry disappears. `Store::gc`, `unroot_generation` and the test at `crates/store/src/lib.rs:562-598` exist. | **Matches.** One gap: the Phase 4 deliverable asks for a "minimal cgroup policy", and process groups were used instead. This is disclosed in `docs/phase4-runtime.md:45` but not in the gate record. A daemon that calls `setsid()` escapes cleanup. |
| **Phase 5 gate** (two-generation reboot rollback, mutable data survives) | `bootstrap/test-qemu-boot.sh:79-127` covers `ruix image select`, the `/var/data/fixture` checks and the debugfs readback. | **Matches.** |
| **Phase 3 gate** ("CLI built the selected core packages… without undeclared host tools") | OpenSSH, OpenSSL, Linux, zlib, BusyBox and musl were built by package-specific Rust helpers (`ruix-openssh-build`, `ruix-linux-build`, …) compiled by the host's glibc rustc and imported as seeds (`bootstrap/prepare-openssh.sh`, `prepare-linux-kernel.sh`). `scheme/packages/` has no OpenSSH, OpenSSL or Linux recipe. | **Generous.** Literally true, and the entry does mention the "retained helpers", but the build logic for those packages lives in unlisted host-built binaries, not in recipes. |
| **Phase 6 slices** (zlib, binutils, GCC stage 1 "functionally verified") | The recipes and prepare scripts exist. The checks themselves (zlib round trip, `ld --version`, the GCC hello program) **aren't in the repo**: searching for their output strings finds only plan.md. The GCC check needed the SDK's `as`/`ld` and `-fno-use-linker-plugin`. | **Partly overstated.** The slices ran, but you can't re-check them from the repo, and the rebuilt GCC isn't yet a standalone toolchain. Binutils and GCC stage 2 (`docs/phase6-selfhost.md:24`) and the support tools are still open, so Phase 6 has more left than Rust. |

**Also noted:**
- The GCC entry blames "GCC's **glibc-linked** LTO plugin". That's probably backwards: GCC was built with the musl compiler, while the SDK `ld` is the glibc-hosted binary. Check with `readelf -d` on `liblto_plugin.so`.
- `docs/phase6-selfhost.md:52-60` ("linker 'cc' not found") is out of date.
- §8 isn't in time order: newest Phase 6 entries first, then 11-21 Phase 3, then Phase 0–2, then Phase 3–6 again. That makes it hard to audit.

---

## 3. The Rust slice blocker

### Why the GLIBC_PRIVATE errors happen
I don't think this is a mismatch between glibc versions.
- `prepare-rust-rebuild.sh` copies the loader and the libraries from the same host in the same run, and both hash checks pass.
- `libc.so.6` has undefined references (`_rtld_global`, `_dl_allocate_tls_init`, …) that are defined in `ld-linux-x86-64.so.2`, which it lists as `DT_NEEDED`.
- `ld.bfd` searches for `DT_NEEDED` libraries in its sysroot and default paths. The SDK linker is a musl cross linker, so it never finds `/lib64/ld-linux-x86-64.so.2`, and reports the symbols as undefined.
- Debian's `libc.so` linker script normally adds it with `AS_NEEDED(/lib64/ld-linux-x86-64.so.2)`.
- The same rename trick worked in Phase 3 (`bootstrap/prepare-uutils-build.sh:17`) because that link went through lld. As far as I know, lld only checks a shared library's undefined symbols when it can load all of that library's `DT_NEEDED` entries, so it didn't complain.

You could clear the symptom with a linker script `GROUP(libc.so.6 libc_nonshared.a AS_NEEDED(ld-linux-x86-64.so.2))` or `-Wl,-rpath-link`.

### The bigger problem is the approach itself
- The "host" compiler (`x86_64-linux-gcc`) is the Buildroot **musl** compiler (plan.md:1304). Host C/C++ code would be compiled against musl headers, musl-built `libgcc` and musl-built **libstdc++**, then linked against Debian glibc.
- LLVM is C++. Linking a musl libstdc++ with glibc mixes two C libraries in one process.

There are also blockers you'll hit right after the link works:
- **No `cmake`** in the sandbox. The config has no `[llvm]` section, and a source tarball can't use CI LLVM, so it will try to build LLVM.
- **No `musl-root`** for the musl target. As I understand it, the bootstrap needs it to copy musl's own CRT objects and `libc.a`.
- **`channel = "1.98.1"` isn't a valid channel name**; use `"stable"`.
- **The install phase's `stage1/bin/cargo` path is probably wrong.** Tools usually land in `stage1-tools-bin`; please confirm.
- **Not enough disk.** This host has **4.1 GB free, 2 cores and 10 GB RAM**. Rust plus LLVM stage 1 needs about 20–30 GB and many hours at `-j1`.

### Recommendation: (d), build Rust natively on musl with no glibc at all
- **Stage 0:** pin the `x86_64-unknown-linux-musl` *host* rustc/cargo/std components from the same 1.98.1 channel manifest. musl is a tier-2 host target, but confirm `pkg.rustc.target.x86_64-unknown-linux-musl` is in `channel-rust-1.98.1.toml`. They run under the musl loader you already have.
- **Config:** set build = host = target = musl. Use the rebuilt GCC plus the already musl-hosted **rebuilt binutils** (`binutils-out`) for cc/cxx/ld. Set `musl-root=/tmp/sysroot/usr`, and `crt-static=false` for the host so proc macros can load as dylibs. Alpine's rust APKBUILD is a working reference.
- **Split into separate derivations:** Python (built from source with the musl GCC, or the python-build-standalone musl build as a temporary seed), cmake, LLVM from the tarball's `src/llvm-project` (then point `llvm-config` at it), and rustc/cargo. A rustc failure then doesn't rebuild LLVM.
- **Gate on a stage 2 build**, then rebuild ruix as a static musl binary. `ruix-init` already builds that way.

This drops `gnu-loader`, `gnu-rust-libs`, the four CRT seeds, the GNU Python and the SDK's host compiler from the Rust closure, and it matches the musl userland.

### Why not the other options
- **(a) Align to one Debian glibc:** versions aren't the problem, and the musl header/libstdc++ mismatch stays.
- **(b) Static host artifacts:** static glibc doesn't work for rustc. `rustc_driver` is a dylib and proc macros are loaded with `dlopen`.
- **(c) Full glibc sysroot:** this would work, but it needs a separate GCC that targets glibc, and it makes a Debian sysroot a long-lived seed that Phase 7 then has to remove. Only consider it if the Phase 7 Rust chain turns out to require glibc, and in that case build glibc from source.

---

## 4. Phase 7 plan

### Before starting (finish Phase 6 on musl only)
- Binutils and GCC stage 2 with the in-store `as`/`ld`.
- Make, awk, Perl, Python and cmake built from source.
- Rust per §3, the rebuilt ruix, and one representative system image.

Engine work needed first:
- Steel imports and pure functions.
- Packages referenced by name, with no raw IDs or store paths in recipes.
- A single entry point that builds a whole chain.
- The IR v5 freeze.
- A `ruix seeds <drv>` command that prints the transitive seed closure.
- A machine-readable trust inventory covering every `import-seed`, including the helpers and host image tools.
- Every functional check as a committed script or a test derivation.

### Trust-reduction ladder

| Step | Replace | New source chain | Main risks |
|---|---|---|---|
| **R1** | Host-copied GNU bits (loader, the libs bundles, CRTs, mawk, make, perl-seed, bison/flex `.deb`s, Alpine libelf) and the about 20 `ruix-*-build` helpers | Rebuild from source with in-store GCC; migrate the helpers to Steel recipes | Kernel build tooling (Perl, libelf). Hidden dependencies on the host. |
| **R2** | Buildroot SDK `d5d85d17…`, BusyBox `b7b1e25a…`, musl loader `54e966cc…` | Use **live-bootstrap / stage0-posix** as the reference: it's built on musl, which suits ruix better than Guix's glibc-based chain. hex0 → … → M2-Planet → mescc-tools → GNU Mes → TinyCC → musl → old GCC → GCC 13 | Its scripts assume fixed paths, so they need patching for the `/ruix/store` layout. The amd64 Mes/stage0 path is less proven than i386. Builder argv must work without `/bin/sh`. |
| **R3** | The Python, Perl and cmake seeds | Build them from source on the R2 toolchain | Pre-generated files inside source tarballs. Record a policy for them. |
| **R4** | Rust 1.98.1 binary components (`e974f036…`, `ea1de9f9…`, `fa3ff450…`, `bd9f3588…`) | **mrustc** + minicargo → rustc 1.74 (or whichever version current mrustc supports) → one derivation per version up to 1.98.1, sharing an in-store LLVM across compatible versions, as Guix does | mrustc on a musl host is less exercised, so try it early. About 25 sequential builds at several hours each on 2 cores. Run GC between steps. |
| **R5** | Host-built `ruix` (rustc 1.99, glibc) and `/usr/bin/bwrap` | Build ruix (steel-core, rusqlite's bundled SQLite, vendored crates as a fixed-output vendor derivation) and bwrap from the chain. Re-run the whole chain with them and require **identical derivation IDs and output hashes**. Evaluate all Steel modules with the old and new ruix and require byte-identical IR. | A matching fixed point doesn't remove trust in the first orchestrator (Thompson). Optionally cross-check the stage0 steps with a second, independent orchestrator. |
| **R6** | Host `mke2fs`, `mtools`, `syslinux`, `debugfs` | Build them in the store (syslinux needs nasm); `ruix image` calls store paths | Syslinux build quirks. |

Gate each step by comparing the R4 Rust output against the Phase 6 Rust output, and the R2 GCC against the Phase 6 GCC. Record old and new hashes, plus `ruix seeds` output before and after.

### Final trust boundary to aim for
- The stage0 hex0 (plus kaem) seed bytes, and upstream *source* archives pinned by SHA-256.
- The orchestrator binary used for the *first* run, plus bwrap, the host kernel, and the CPU/firmware (SeaBIOS/QEMU).
- The booted kernel itself is built from source.
- State the remaining limits explicitly rather than setting a seed-size target.

---

## 5. Top risks, ranked

1. **Resources.** The host has 4.1 GB free, 2 cores and 10 GB RAM. The Rust/LLVM build and the Phase 7 chain can't finish on this disk. Get at least 100 GB, split the large derivations, and run GC between steps.
2. **The Rust slice approach is unsound** (§3). Switch to building natively on musl; with the current setup, more blockers (cmake, `musl-root`, the C++ mix) follow right after the link.
3. **Recipe language and orchestration.** No abstraction, hardcoded store paths and IDs, and bash scripts setting build order. Fix this before Phase 7, or the chain won't be maintainable or self-describing.
4. **No seed inventory or measurement.** Host-copied seeds have drifting hashes and helpers aren't listed. Add the trust inventory and `ruix seeds` now; every Phase 7 gate depends on them.
5. **Checks can't be reproduced from the repo.** The Phase 6 functional checks exist only as prose, but the Phase 7 gate explicitly requires a reproducible validation procedure. Commit them as test derivations.
6. **IR churn** will cause rebuilds lasting days. Freeze IR v5.
7. **Record and docs drift.** §8 is out of order and `phase6-selfhost.md` is stale. Restructure §8 by phase and in time order.
8. **Server-OS security debt:** the setgroups shim and uid-0 privilege separation inside the VM, process groups instead of cgroups, and the host image tools in the trusted base.

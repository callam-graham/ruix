# Phase 6 self-hosting recipe plan

> Phase 7 R1 (2026-12-08) retired the SDK-era entry points this plan describes
> (`bootstrap/prepare-*.sh`, `bootstrap/examples/`, `scheme/packages/`,
> `bootstrap/seed-manifest.toml`); they are in git history up to commit
> 74618ea. The source-built chains in `scheme/chains/` (R2–R6) replace them.
> Phase 6 was closed as superseded by Phase 7 on 2026-12-08; the closing
> entry in [`plan.md`](../plan.md) maps its gate to Phase 7's evidence.

Phase 6 starts from the imported Buildroot 2025.02.12 SDK and the pinned Rust
1.98.1 components recorded in [`bootstrap/seed-manifest.toml`](../bootstrap/seed-manifest.toml).
The SDK is a locally generated artifact (SHA-256
`d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406`), not an
upstream binary release. Its target is `x86_64-buildroot-linux-musl`; its
executables run on the GNU host and require their separately declared host
loader/library closure. Rust's host tools likewise need that GNU runtime, while
the target standard library is `x86_64-unknown-linux-musl`.

## Recipe order

All downloads become hash-verified source inputs before ordinary derivations.
Ordinary derivations run offline in the normal namespace builder, with declared
inputs/runtime mounts and the existing ELF interpreter and `DT_NEEDED` audit.
Every compile command must explicitly request one job (`-j1` or the tool's
equivalent); this matters especially for GCC and LLVM/Rust builds.

| Recipe | Pinned source and inputs | Result / purpose |
| --- | --- | --- |
| Binutils bootstrap rebuild | GNU binutils 2.43.1 source already present in the pinned Buildroot download cache; SHA-256 `13f74202a3c4c51118b797a39ea4200d3f6cfbe224da6d1d95bb938480132dfd`. Build with the imported Buildroot SDK's host-executing cross tools, plus declared GNU host runtime and build support tools. | Rebuild the target binutils tools for `x86_64-buildroot-linux-musl`; this is the first component recipe and exercises the imported cross compiler from a store derivation. |
| GCC stage 1 | GCC 13.4.0 source from the pinned Buildroot source cache/configuration, with its pinned prerequisite sources (GMP, MPFR, MPC, ISL) and stage-0 binutils. | Build a replacement target compiler using the imported Buildroot GCC seed. The seed remains trusted at this transition. |
| Binutils stage 2 and GCC stage 2 | Same pinned binutils and GCC sources/configuration, built by stage-1 GCC/binutils. | Rebuild the C/C++ toolchain with the newly built compiler. Compare functional probes and output hashes against stage 0; equality is an observation, not a prerequisite or proof of seed removal. |
| Support tools | GNU Make 4.4.1, Bison 3.8.2, Flex 2.6.4 and Perl 5.40.1 from their exact source archives and hashes recorded in the Buildroot package metadata/seed notes. Build order follows their actual dependency requirements; Perl may initially be the recorded host seed. | Provide build-time tools as store inputs rather than ambient host commands. Any host-executing Perl/runtime closure remains an explicit assumption until replaced. |
| Rust bootstrap Python | CPython 3.13.9 `install_only` from python-build-standalone release `20251014`, x86-64 GNU archive; SHA-256 `b4b0204658930337c85c321b49ed2585fe544097a72bc76dcf0b77e49fff8473`. | Declared runtime input for Rust's `x.py` bootstrap; the complete standard library is available inside the build sandbox. |
| Rust/Cargo | Rust 1.98.1 source release matching the pinned `rustc`, `cargo`, host `rust-std`, and musl `rust-std` component archives. Include the pinned source/build prerequisites and vendored crate inputs; Rust's bootstrap stage uses the imported Rust seed. | Build host rustc/Cargo and the musl target standard library, then use rebuilt Cargo/rustc to build ruix and representative Rust packages offline. This recipe is substantially heavier than the C toolchain and is a later Phase 6 slice. |

Rust source input pin: `https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-src.tar.xz`, SHA-256 `be1816e7f6c40abb90245ad6e024bed2a7e88d7dda4561e4d5470207df616b9f` (official `.sha256` sidecar). The source archive is imported as `rust-source` by `bootstrap/prepare-rust-rebuild.sh`.

The Rust bootstrap also uses the CPython 3.13.9 x86-64 GNU `install_only`
runtime from python-build-standalone release `20251014`:
`https://github.com/astral-sh/python-build-standalone/releases/download/20251014/cpython-3.13.9+20251014-x86_64-unknown-linux-gnu-install_only.tar.gz`,
SHA-256 `b4b0204658930337c85c321b49ed2585fe544097a72bc76dcf0b77e49fff8473`.
The digest is published on the GitHub release asset listing; the release does
not expose a separate `.sha256` asset. The archive includes the Python standard
library and is unpacked as a declared Rust recipe input, with its `bin/python3`
linked into the build tools directory. The binary has a `DT_NEEDED` dependency
on glibc `libutil.so.1`, so the Rust recipe uses a private GNU runtime bundle
that includes this host library (SHA-256
`e3981d10efd152a53f083e38f5f9ddde7a049c85d0ab388a5eec91b52fc98a11`); the
bundle archive SHA-256 is
`e36b71ffa8f818aaf1169a867b70904c43a2b3f94f816a55f4a3c8e359d6b36e`.

The source tree, generated configuration, patches, toolchain target/build
triplets, environment, and install selections must all be derivation inputs or
hashed recipe data. No recipe may fetch during an ordinary build. The first
binutils recipe should use a small `--disable-nls --disable-werror` cross build
and install only the target binutils outputs needed for the next stage; broad
host binutils utilities are not automatically part of the target toolchain.

## Rust bootstrap status

The pinned Python runtime is now a declared input to `scheme/packages/rust.scm`.
The rerun installed the stage0 Rust components, launched `x.py`, and entered
bootstrap Cargo compilation. It stopped because the sandbox has no declared
host C linker (`linker 'cc' not found` while compiling `proc-macro2`). No stage1
Rust output was published. A declared host C compiler/linker and verification
that `x.py` receives a one-job Cargo setting are prerequisites for another
attempt; no Rust source rebuild gate is claimed.

## Trust boundary and two-stage compiler plan

The imported Buildroot GCC is the stage-0 C compiler. It builds stage-1 GCC
from the pinned GCC sources. Stage-1 GCC then rebuilds GCC (and the associated
binutils stage) from those same pinned sources. This two-stage process checks
that the in-store toolchain can drive its own source build and permits functional
and output-comparison measurements. It does **not** remove trust in the
Buildroot GCC/SDK, the imported Rust compiler/Cargo used to bootstrap Rust, the
host runtime closure, the running kernel, or the ruix builder that executes the
derivations. Further seed reduction belongs to Phase 7.

## Resource and host assumptions

Reproduction requires Linux with unprivileged user, mount, PID, UTS, IPC and
network namespaces permitted, `/usr/bin/bwrap`, and enough temporary disk for
multiple extracted source trees, GCC build trees and retained store outputs.
Use one build job throughout. GCC/binutils can take hours; Rust's source build
requires substantially more CPU time and disk than the first binutils slice.
The historical Buildroot seed was built on Debian 13.6 x86-64 with GCC 14.2,
GNU Make 4.4.1 and glibc 2.41. Those host facts and the SDK's GNU runtime
requirements remain material; a recorded pin is not a claim of cross-host
bit-for-bit reproducibility.

## First-slice status

The initial IR v4 binutils fixture was lowering evidence only. A subsequent
zlib recipe was added at `scheme/packages/zlib.scm`, with configure, `make -j1`,
install selection, and SDK/source staging. `ruix check-recipes` accepts it.
The pinned `d7a06547…` input is the existing zlib 1.3.2 archive (as identified
by `bootstrap/seed-manifest.toml`), despite the requested shorthand “zlib 1.4”.

This is not yet an executable source rebuild. Inspection confirms the Rust
builder still stages phase operations and invokes only the declared builder;
it does not execute phase `argv`, environments, or install selections. The
new prepare script attempted the build, but stopped earlier because a
registered `gnu-libs` output in the existing bootstrap store has writable
files. Its broad initial setup attempt also stopped on writable files in a
registered Rust std output. No zlib compile time or produced library is
available to report. Next: implement and test the constrained phase runner,
use a clean additive store namespace or repair/recreate those derivations
without deleting the bootstrap staging directory, then rerun the zlib build
and link/run a consumer against its output. No Phase 6 demonstration gate is
claimed.


The Rust GNU host linker startup objects are imported individually from Debian
13.6 `/usr/lib/x86_64-linux-gnu` as pinned seeds: `Scrt1.o`
(`4ca31259aeea8415b60fe566c00cecfa5858f1103296b8043f175ccf2489f00ec`),
`crt1.o` (`8cd1a50edd44a4ded5856bf2254dc106401b37c285dcc55a594475438cd6ec1a`),
`crti.o` (`78acef26a7007f5320c98633376f2903e33895e694fbc2b91d189b38addbca8a`),
and `crtn.o` (`121f2a5f12b13471dd8c7dabe3ff334df08540c270564d1a2b3c47ecbd8d3101`).
The Rust recipe stages these as `/tmp/hostcrt/{Scrt1.o,crt1.o,crti.o,crtn.o}`
and supplies `-B/tmp/hostcrt/` to GNU host links only.


## 2026-11-27 Rust host CRT rebuild result

The four pinned host startup objects are now declared recipe inputs and staged
under `/tmp/hostcrt`. A host-only GCC wrapper passes `-B/tmp/hostcrt/`; target
`x86_64-unknown-linux-musl` settings remain unchanged. The build reached
bootstrap Cargo compilation but did not publish a Rust output. After the CRT
path was applied, rust-lld could not find GNU runtime libraries. A diagnostic
run forcing `ld.bfd` and aliasing the runtime `.so.6` files reached the linker,
but failed with unresolved `GLIBC_PRIVATE` symbols such as
`_dl_signal_exception@GLIBC_PRIVATE` and `_rtld_global@GLIBC_PRIVATE`. These
shared objects do not replace the host glibc `libc.so` linker script and
`libc_nonshared.a`. No rebuilt rustc/cargo functionality was verified.

# Phase 6 self-hosting recipe plan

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
| Rust/Cargo | Rust 1.98.1 source release matching the pinned `rustc`, `cargo`, host `rust-std`, and musl `rust-std` component archives. Include the pinned source/build prerequisites and vendored crate inputs; Rust's bootstrap stage uses the imported Rust seed. | Build host rustc/Cargo and the musl target standard library, then use rebuilt Cargo/rustc to build ruix and representative Rust packages offline. This recipe is substantially heavier than the C toolchain and is a later Phase 6 slice. |

Rust source input pin: `https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-src.tar.xz`, SHA-256 `be1816e7f6c40abb90245ad6e024bed2a7e88d7dda4561e4d5470207df616b9f` (official `.sha256` sidecar). The source archive is imported as `rust-source` by `bootstrap/prepare-rust-rebuild.sh`.

The source tree, generated configuration, patches, toolchain target/build
triplets, environment, and install selections must all be derivation inputs or
hashed recipe data. No recipe may fetch during an ordinary build. The first
binutils recipe should use a small `--disable-nls --disable-werror` cross build
and install only the target binutils outputs needed for the next stage; broad
host binutils utilities are not automatically part of the target toolchain.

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

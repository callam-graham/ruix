# Development bootstrap and Phase 5 QEMU rollback evidence

## Phase 5 two-generation reboot rollback (passed 2026-11-25)

Phase 5 uses Syslinux with SeaBIOS legacy BIOS. `ruix image` assembles an MBR
image with an active 64 MiB FAT boot partition and an ext4 root partition
labelled `RUIXROOT`. It initializes FAT with mtools, installs Syslinux, copies
Syslinux's `mbr.bin` to the MBR (searched at `/usr/lib/SYSLINUX/mbr.bin`,
`/usr/lib/syslinux/bios/mbr.bin`, `/usr/share/syslinux/mbr.bin`, or
`RUIX_SYSLINUX_MBR`), and populates ext4 with `mke2fs -d`; no root access or
loop device is used. Host tools are found on `PATH` (plus the sbin
directories); a missing tool is reported before any work starts. Every inode
is then set to uid 0/gid 0 with `debugfs -w`, except account home directories,
which belong to their account. Each Syslinux `LABEL <id>` entry passes
`ruix_generation=<id>` on the kernel command line; the first supplied
generation is the initial default. A failed assembly removes the partial
image.

### Per-generation root views (updated after the 2026-11-27 review)

Every selected generation has a complete root view under
`/ruix/generations/<id>/`: `etc/` holds its `passwd`, `group`, `shadow`
(mode 0600, `*` passwords), `ruix/system.json` and its static files under
`/etc`; `managed-files` lists those `/etc` paths; `profile` links to its
profile store path. `/ruix/current` links to the booted view and `/bin`, `/lib`
and `/libexec` link through `/ruix/current/profile/`. At every boot the
initramfs finds the root by its ext4 label, mounts it read-only, checks it,
remounts it read-write, deletes the `/etc` files the previous generation managed,
copies the selected view's `etc/` over `/etc`, points `/ruix/current` at it and
starts `ruix-init /etc/ruix/system.json`. An unknown `ruix_generation` falls
back to `/ruix/current` with a console message. Rolling back therefore switches
accounts, `/etc` configuration and the userland together, while unmanaged files
(SSH host keys, `/var/data`) persist. The profile is the generation's only
package, or the package named by `provenance.profile` when it lists several.

Before this change the image took accounts, `system.json` and the `/bin` links
from the first generation only, so selecting an older generation kept the newer
userland; the gate did not notice because both test generations shared one
profile and account table. The gate now gives the second generation an extra
`operator` account and checks it appears only in that generation.

The OpenSSH demonstrations need a no-op `setgroups`/`initgroups` preload
because sshd's privilege separation runs as uid 0 in these unprivileged tests.
This is a **demo-only trust exception**. Its source is
`bootstrap/setgroups-shim.c`; `bootstrap/build-setgroups-shim.sh STORE_DIR`
compiles it with `CC` and imports it as the `setgroups-shim` seed. `ruix image
--ssh-shim <seed store path>` accepts only a registered seed, verifies its hash,
installs it at `/ruix/local/lib/setgroups-shim.so` (outside the store, so no
store object is modified) and records its store path and hash in
`/ruix/local/manifest.json`.

The complete gate is `bootstrap/test-qemu-boot.sh`. It makes two distinct
manifests (`phase5-first` and `phase5-second`) with different `/etc/ruix/revision`
contents and service markers, imports both, and builds one image containing
both generations. It boots gen2 by default under multi-threaded TCG (this host
has no `/dev/kvm`). Host SSH over QEMU user networking (`hostfwd` port 2222)
checks gen2's revision and `/run/ruix/generation-marker`, creates
`/var/data/fixture` with exact text `ruix phase5 mutable fixture v1`, reads it
back, and syncs the guest.

The host then selects gen1 with `target/debug/ruix image select <image>
<gen1-id>` and reboots the same image. There is no guest-facing next-boot
selection command, so the test uses the host selector between boots. The
selector updates the FAT config using mtools' `image@@1048576` partition offset
(the FAT partition starts at 1 MiB in this MBR disk). After the second boot, SSH verifies
`/etc/ruix/revision` is `first`, the service marker is
`RUIX_GENERATION_FIRST`, the gen2 marker is absent, and the mutable fixture is
unchanged. Serial assertions on both boots verify initramfs manifest discovery,
Rust `ruix-init` as PID 1 loading the selected per-generation manifest, and
service startup. Finally, debugfs reads `first` and the exact fixture contents
from the ext4 root image.

`/var/data` is mutable data on the shared ext4 root, outside the immutable
store objects and generation manifests. Selecting an older system generation
does not restore old mutable data. The test syncs before stopping each QEMU
process; it does not test orderly guest shutdown. SSH host keys persist in this
shared root and are generated only when absent. The initramfs installs the
selected generation's `/etc` view and `ruix-init` applies its remaining static
files before services start, so configuration follows the selected generation
on each boot.

Repeat on a host with enough temporary space (the image is about 1.1 GiB):

```sh
mkdir -p /var/tmp/ruix-phase5
store=$HOME/.cache/ruix-phase3/source-store
TMPDIR=/var/tmp/ruix-phase5 \
RUIX_SOURCE_STORE=$store \
RUIX_PROFILE=<core-profile-out store basename> \
RUIX_KERNEL=$store/store/<linux-kernel-out basename> \
RUIX_BUSYBOX=$store/store/<busybox-package-out basename> \
RUIX_SETGROUPS_SHIM=/path/to/setgroups-shim.so \
RUIX_QEMU_IMAGE=/var/tmp/ruix-phase5/rollback.img \
  bootstrap/test-qemu-boot.sh
```

The script no longer hardcodes the original host's store paths or output
hashes; it requires these variables and exits with status 77 when a host tool
(QEMU, mtools, syslinux, debugfs) is missing. The 2026-11-25 run used the
`/home/hermes/ruix-bootstrap` store recorded below. The image changes above
have not yet been re-run through this gate.

The image command refuses to overwrite an existing image; use a fresh output
path for each run. The script builds the workspace and static musl `ruix-init`,
imports the test generations into a temporary hard-linked store view, boots
both times with a 600-second TCG timeout, and removes its temporary staging
store on exit. The source seed store and kernel are not modified.

Earlier entries in this file record the staged bootstrap and first boot
investigation. The Phase 5 gate above supersedes the initial failure and
single-generation status recorded in those historical notes.

`seed-manifest.toml` lists every seed the bootstrap scripts import
(`[[imported_seed]]`, with `host_provided` marking host-copied or host-built
bytes) and pins Buildroot 2025.02.12 and the Rust 1.98.1 host and
musl-target components. The Buildroot release notice contains a signed SHA-256;
the tarball digest matches that notice. The notice signature verified using the
key linked by that notice (fingerprint in the manifest); that key was retrieved
over HTTPS and was not independently authenticated. Rust component hashes were
read from the pinned upstream channel manifest; that manifest was checked
against its upstream HTTPS `.sha256` file, not an independently authenticated
signature. Download and hash matching pins bytes, not a complete trust chain.

The initial Buildroot build was started on Debian GNU/Linux 13.6, Linux
7.0.0-3-pve x86-64, GCC 14.2.0, GNU Make 4.4.1, glibc 2.41-12+deb13u4.
Buildroot required `bc` and `rsync`; the host lacked them, so the build used
locally extracted Debian packages (not installed system-wide):

- `bc_1.07.1-4_amd64.deb`, SHA-256
  `d055a11f0f9c5f8fe78b31d502c01dfe46ddf9c24f753aaddadaaff95fcc75ad`.
- `rsync_3.4.1+ds1-5+deb13u4_amd64.deb`, SHA-256
  `8aa122f6ba8d2ff112c72bb9814ee096ee516f0213b36b98bbe79c83c92fb226`.

The selected C target is `x86_64-buildroot-linux-musl`; Rust's corresponding
userland target is `x86_64-unknown-linux-musl`. The Buildroot toolchain itself
executes on the GNU host, and its host dynamic-loader/library closure is not the
same as the musl target libraries. Capture and import that execution closure
before attempting to run the toolchain in an isolated derivation.

This file records an in-progress bootstrap, not a completed seed import or a
reproducibility claim. The Rust archives are individually hash-pinned but are
not yet imported as an executable closure. Buildroot itself builds using ambient
host tools and downloads sources; later builds must use explicit verified store
inputs as described in the plan.

## Completed Buildroot seed build

The pinned configuration completed on the recorded host. Its GCC 13.4.0
cross-compiler built a statically linked x86-64 musl C hello-world, which ran
on the host. The generated BusyBox shell also ran in an unprivileged Bubblewrap
user, PID, mount and network namespace with just the BusyBox binary and its musl
interpreter mounted. The checks used the Buildroot output directly, not store
inputs. On this host the relevant output hashes were:

- BusyBox: `b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d`.
- musl loader/libc: `54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440`.
- GCC toolchain wrapper: `ec40929cd19244240e56d06ae0829c1cd9db9c7893a68a3001cab08832858265`.
- GCC driver: `ea15d258b8d4b947ec9e06227ad5e41d430aa6329046311da79877ecc382c403`.

The driver and wrapper are GNU-host executables and depend on the host loader
and libc; the complete compiler execution closure, including its subordinate
programs and target sysroot, still needs to be recorded and imported. The
Buildroot output records build paths and is not yet a portable store artifact.
These observations do not establish the Phase 3 profile or package-build gate.

## Store-imported SDK and provisional profile

`make sdk` produced the locally generated Buildroot SDK archive with SHA-256
`d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406`.
`bootstrap/prepare-buildroot-demo.sh` requires this exact archive and the
recorded Buildroot outputs, imports them as verified seeds, and builds the
examples. The SDK archive is a locally generated artifact: the hash is not an
upstream release checksum, and the Buildroot SDK archive process has not been
shown to be reproducible across machines.

The C example unpacks the SDK in an offline derivation, then runs its cross
compiler with an explicitly declared GNU loader and runtime. The result is a
static x86-64 musl executable, SHA-256
`02dd434dbb951e7fae6d623832643bbb9ade5a03ede5e617ab6b15f7e3a55a55`,
which ran alone in an isolated namespace. This checks the dependencies exercised
by this compilation, not every program in the SDK.

`bootstrap/examples/cargo-version.scm` also ran the pinned Cargo 1.98.1 binary
with the declared GNU runtime in an offline derivation. A second example,
`bootstrap/examples/cargo-hello.scm`, uses pinned Cargo and rustc to compile
a dependency-free musl program in an offline derivation. Its static PIE output
had SHA-256 `eae157d3fce042306ff84ba835ca8558e7174693033d2fde1be7abe4143603aa`
and ran alone in an isolated namespace. The narrowly scoped helper is a
bootstrap demonstration; dependencies, build scripts and procedural macros are
not yet covered.

The first provisional profile links the Buildroot BusyBox and musl seeds and
the store-built Rust hello program. `ruix closure` reported those three objects
and the profile; mounting only those objects in an isolated namespace ran both
the shell and Rust hello. At that point the remaining package recipes, seed-tool
closures, and Phase 3 gate were still open.

## Verified source prototype

`ruix fetch-source URL SHA256 NAME --store DIR` downloads a source archive
outside the build sandbox and registers it as a verified single-file seed. It
is separate from the network-enabled fixed-output derivation described below.
`ruix unpack-source ARCHIVE DEST tar.xz` can inspect an archive outside the
store. `crates/source` also provides the same extractor as a builder executable;
its input label must be `source`, its output label `out`, and its sole argument
is `tar`, `tar.gz`, or `tar.xz`. Relative links are supported only if their
resolved link graph remains inside the archive; absolute or escaping links and
special files are rejected. Some valid upstream archives may still be rejected.

The development helper was built with rustc 1.99.0
(`b940084d7eb6a299eb4bfeb8e34901bc051e7ac4`) and the workspace `Cargo.lock`:

```sh
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR=/tmp/ruix-phase3-bootstrap/helper-target \
  RUSTFLAGS='-C target-feature=+crt-static' cargo build --release \
  --target x86_64-unknown-linux-gnu -p ruix-source
sha256sum /tmp/ruix-phase3-bootstrap/helper-target/x86_64-unknown-linux-gnu/release/ruix-source
RUIX_SOURCE_HELPER=/tmp/ruix-phase3-bootstrap/helper-target/x86_64-unknown-linux-gnu/release/ruix-source \
  CARGO_BUILD_JOBS=1 cargo test -p ruix-cli --test phase3_unpack -- --nocapture
```

On this host the helper SHA-256 was
`5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3`.
`file` identified it as a static PIE. The integration test imports that helper
and a source tar as explicit seeds, evaluates the Steel `unpack-source` helper,
and unpacks the archive in the ordinary offline namespace build. Without
`RUIX_SOURCE_HELPER`, this particular demonstration is reported as not run;
it is not evidence that the complete Phase 3 gate passed. A separately fetched
and verified Cargo 1.98.1 archive was also unpacked inside a derivation using
the earlier regular-file-only helper (`89c3a05b6e402702a8a2e0e2a528665256ebefc855f21bc341822fa8e4b733d9`); its
extracted `cargo` binary SHA-256 was
`da77c8b33849312255ccde3179198ada4c8deb370488d050286146b1d1b27e14`.

The binary is dynamically linked and names `/lib64/ld-linux-x86-64.so.2`.
Its `ldd` output on the development host included `libdl.so.2`,
`libgcc_s.so.1`, `librt.so.1`, `libpthread.so.0`, `libm.so.6`, and `libc.so.6`.
The Rust compiler additionally uses its packaged `librustc_driver` and LLVM
shared objects and host `libz.so.1`. These are observations, not yet a verified
or imported complete execution closure. `ruix closure` traverses references
recorded in store outputs; it does not infer ELF interpreter or `DT_NEEDED`
requirements, and must not be treated as proof that an executable can run.

## Offline Rust compiler demonstration

`bootstrap/prepare-rust-demo.sh` records and recreates the initial Rust-only
proof on the matching Debian 13.6 host. It builds three static development
helpers, imports them and the named GNU host runtime as hash-verified seeds,
fetches the pinned Rust compiler and standard-library archives, then builds
`bootstrap/examples/rust-hello.scm`. The example assembles a sysroot from the
three declared Rust outputs and uses the Rust-provided `rust-lld` to compile
`hello.rs` for `x86_64-unknown-linux-musl` in an offline derivation.

On the recorded host, the result was a static x86-64 ELF with SHA-256
`05a6acaaa14daf8b901a6daff791fb29fc93d2e59271e6d17d0ed358518a8b1f`.
It printed `hello from ruix musl` when mounted alone and executed in an
unprivileged Bubblewrap user, PID, mount and network namespace. This is a
controlled Rust compiler proof, not yet a coreutils build or a Phase 3 gate.
The generated helper, loader and GNU runtime hashes in the example are specific
to the recorded host; differing artifacts must be recorded and intentionally
updated rather than accepted under those hashes.

The current `ruix-run` development helper has SHA-256
`2312da3b61868aca111d8d8cbd29cf497edec0cd1a5440825173d6d18a53c42e`;
`ruix-sysroot` has SHA-256
`cabd8f6d9295ed02c56f817d180095c0b8100643a2d02a820e2ed8a3230b61c5`.
The GNU runtime archive SHA-256 is
`2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c`;
its glibc loader SHA-256 is
`438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0`.
These hashes identify local development seed artifacts and do not establish a
portable or source-bootstrapped trust root.

## Offline uutils build and profile

The published `coreutils` 0.12.0 crate and its upstream `Cargo.lock` are pinned
in `seed-manifest.toml`. The copied lock file records the 488 registry packages
and their checksums. On the development host, `cargo vendor --locked
--manifest-path <coreutils-0.12.0>/Cargo.toml <vendor-dir>` prefetched those
packages, and GNU tar with sorted names, numeric owner/group 0 and mtime 1,
piped into `xz -T1 -3`, produced the recorded vendor archive hash. To recreate the archive, first verify and extract the pinned crate, then run
`cargo vendor --locked --manifest-path <extracted-crate>/Cargo.toml <vendor-dir>`.
From the vendor directory, run `tar --sort=name --mtime=@1 --owner=0 --group=0
--numeric-owner -cf - . | xz -T1 -3 > <archive>` and verify the recorded SHA-256.
`bootstrap/prepare-uutils-sources.sh` imports that archive and the pinned crate,
then unpacks both through offline derivations. On the recorded host, both
outputs were successfully built in the offline sandbox. It expects the archive at
`$RUIX_BOOTSTRAP_DIR/downloads/coreutils-0.12.0-vendor.tar.xz` (or under the
default cache directory). Host Cargo also resolved the pinned lockfile against the vendor directory
with `cargo metadata --offline --locked`.

`bootstrap/prepare-uutils-build.sh` builds the selected `echo` utility with
`cargo build --offline --locked --no-default-features --features echo` in an
offline derivation, using the pinned Rust and Cargo archives, vendor tree and
the explicitly imported host GNU linker inputs. Those inputs include the
recorded host's GCC 14 startup objects and glibc libraries, archived as
`b41654c5e692275abd6f5b5e2b08f1ca182239a596256343ae99850b21919d27`.
This is a development seed, not a source-built or portable host toolchain.
The static musl uutils binary had SHA-256
`bb73b2fef91741989d1099acf05263632075c33cfb5403dfc04b9a434793debf`.

A second profile contains the Buildroot BusyBox shell, its musl loader, and the
store-built uutils binary. Mounting only its `ruix closure` in an isolated
namespace ran `/bin/sh -c '/bin/echo hello-from-uutils-profile'`. The compiler remaps the source and vendor paths; the resulting closure contained
only the profile, BusyBox, musl and uutils binary. This exercises one Rust utility and shell, not
the still-missing package recipes or the full Phase 3 gate.

The Linux 6.12.73 and musl 1.2.5 source hashes used in the Buildroot seed are
also recorded in `seed-manifest.toml`. They match the hash files shipped with
the pinned Buildroot release; they are source pins, not ruix package recipes.
The extractor accepts harmless global PAX comments, including the one in the
musl 1.2.5 source archive, and rejects global fields that might alter file
interpretation. The upstream Linux and musl archives have been unpacked and published by
offline derivations with the updated helper. `bootstrap/prepare-musl-build.sh`
builds musl 1.2.5 from the verified source in an offline derivation, with the
Buildroot cross-compiler, recorded GNU host `make`, and a declared BusyBox shell
and musl loader. Its shared libc was an x86-64 ELF with SHA-256
`1e5fe14f00f9e7d2e94119859b2df190d1519405dcd6bbc918ea05ebdff32e33`;
the Buildroot shell ran in an isolated namespace with that libc as its loader.
`bootstrap/prepare-rebuilt-musl-profile.sh` assembles a second profile that
selects the source-built musl loader and the store-built uutils binary; mounting
only its recorded closure ran the BusyBox shell and uutils echo in an isolated
namespace. At that point Linux, networking and OpenSSH source build recipes remained.

`bootstrap/prepare-linux-headers.sh` builds Linux 6.12.73 userspace headers in
an offline derivation using the declared Buildroot compiler, BusyBox shell and
host make. The helper runs the kernel's `headers` target and installs only
regular `.h` files, avoiding an undeclared `rsync`. The recorded build produced
1,000 headers, including `asm/unistd_64.h` and the 6.12.73 version header. This
is a headers recipe, not a kernel image build.

`bootstrap/prepare-source-core-profile.sh` builds BusyBox 1.37.0 from the
pinned source and configuration, including its ash shell and `ip` applets. Its
archive is decompressed by a separately declared, hash-verified host `bzip2`
and runtime; the helper replaces BusyBox's hardcoded `/bin/pwd` with the
explicitly supplied PATH applet and builds only the executable target. The
result is a dynamically linked x86-64 ELF, SHA-256
`f40da9e8ead19866b3fa467cf41a6fbda958d02104adf2cccc7f010a6275a6ef`.

The source core profile links that BusyBox, the source-built musl loader and
uutils echo. Mounting only its four recorded closure objects in an isolated
namespace successfully ran the shell, uutils echo and `ip link show lo`.
These provide an initial shell and networking tool; they do not supply the
remaining Linux kernel image or OpenSSH recipes. The source-built BusyBox and
musl derivations still use the recorded Buildroot seed to bootstrap their tools.

`bootstrap/prepare-openssh.sh` builds pinned zlib 1.3.2 and OpenSSH 9.9p2 in
offline derivations. This first OpenSSH build explicitly uses upstream's
**experimental `--without-openssl` mode**, which supports only its limited
internal crypto; it is not a production OpenSSH configuration or part of the
core profile. The derivation builds `ssh`, `ssh-keygen`, `sshd`, and
`sshd-session`, and strips debug information that otherwise retained the SDK
in its runtime closure. The x86-64 executables use the musl loader. In an
isolated namespace the client printed `OpenSSH_9.9p2, without OpenSSL`, and
`ssh-keygen` created an Ed25519 host key with which `sshd -t` passed. A live
connection reached privilege separation but failed because the unprivileged
user namespace disallowed `setgroups`; an actual connection and an
OpenSSL-backed build are not yet verified. The zlib archive came from the
Buildroot source mirror after the upstream URL returned 404, and its digest
matches the pinned Buildroot release.

`bootstrap/prepare-linux-config.sh` generates the Linux 6.12.73 x86-64
`defconfig` in an offline derivation using the recorded Buildroot SDK, GNU make,
and BusyBox. It expects Debian bison 3.8.2 and flex 2.6.4 packages in the cache's
`tools/` directory and verifies their SHA-256 digests before assembling the
pinned host-tools archive. This configuration is not a kernel image. An
experimental image build reached `objtool` but failed because its sandbox did
not provide libelf headers or an unprefixed linker; those dependencies and a
successful image build remain to be implemented and verified.

## Linux kernel image continuation — 2026-11-21

The Perl seed pin in `prepare-perl-seed.sh` was stale for the recorded Debian
host artifact. Two consecutive generations on this host produced the same
SHA-256, `338d444324aba7ecf946cdc4cc46fd6b74afe0966284cadb4dbba63bab4eda79`;
the old pin was `0ef7991928359d22a404ec159ea383a1d4c11448a17f33a2c2e928c889d257e5`.
The installed versions still match the earlier note (`perl-base 5.40.1-6`,
`libcrypt1 1:4.4.38-1`). The new pin is recorded in the kernel recipe and import
script. This is provenance for the locally generated archive, not a claim that
the Debian package bytes were independently authenticated or that another host
will generate the same archive.

Commands run:

```sh
RUIX_BOOTSTRAP_DIR=/tmp/ruix-phase3 bootstrap/prepare-perl-seed.sh
cp /tmp/ruix-phase3/perl-seed.tar /tmp/perl-seed-first.tar
RUIX_BOOTSTRAP_DIR=/tmp/ruix-phase3 bootstrap/prepare-perl-seed.sh
sha256sum /tmp/perl-seed-first.tar /tmp/ruix-phase3/perl-seed.tar
RUIX_BOOTSTRAP_DIR=/tmp/ruix-phase3 CARGO_BUILD_JOBS=1 bootstrap/prepare-linux-kernel.sh
```

Both generated archives hashed to the new pin. The kernel staging script
verified the Perl seed and existing Alpine ELF tool archives, then stopped
because the pinned Debian bison and flex `.deb` inputs are absent from
`/tmp/ruix-phase3/tools/`. Neither the Linux config derivation nor kernel image
derivation ran. Once those host-tool archives are staged, `ruix build` still
requires `/usr/bin/bwrap` to execute the offline derivations; it is missing on
the current host. Thus no kernel compile result is demonstrated or staged.

The package helper migration is also incomplete. The current restricted Steel
language and IR cannot express the required generic phase and output-install
policy; package helper binaries remain operational for bootstrap scripts and
are deprecated as the long-term interface. See
[`docs/phase3-package-recipes.md`](../docs/phase3-package-recipes.md). No final
profile gate was started.

`bootstrap/prepare-fixed-fetch.sh URL SHA256` builds and imports the recorded
static `ruix-fetch` seed (SHA-256
`28afc09e454bcb9028bc7a6c4d3a3401149664640756845dcab09ce6157ed526`)
and a resolver configuration as declared inputs, then builds an IR v3
network-enabled fixed-output derivation. Its output must match the supplied hash.
The resolver bytes affect derivation identity, so the script uses the pinned
`bootstrap/fetch/resolv.conf` instead of the host's `/etc/resolv.conf`
(`RUIX_FETCH_RESOLV_CONF` overrides it and changes the fetch derivation ID). A local HTTP server test verified
the complete path, including rejection of a wrong output hash and network
isolation for ordinary derivations. Direct outbound HTTPS was unavailable on
the development host; HTTPS through this builder has not yet been demonstrated.

`bootstrap/prepare-openssh-ssl.sh` adds an OpenSSL-backed variant of the
OpenSSH 9.9p2 source recipe. Its declared bootstrap input includes the pinned
Alpine 3.21 `openssl-dev` and `libcrypto3` 3.3.7-r2 packages, whose hashes and
source URLs are recorded in `bootstrap/prepare-elf-seed.sh`; this is a binary
crypto seed rather than a source-built OpenSSL. The resulting x86-64 musl
client has SHA-256
`9e5022ac938bae7a9b7fdf77ae03c6a9580e3edf5dc83e7db454de49251e0fd3`.
Its output includes `libcrypto.so.3`, and its recorded store closure contains
only that output. In an isolated namespace `ssh -V` reported OpenSSH 9.9p2
with OpenSSL 3.3.7; `ssh-keygen` generated an Ed25519 key and `sshd -t` passed.
A live SSH connection is not yet verified: the unprivileged user namespace
previously rejected the server's privilege-separation `setgroups` operation.
Continuation on the same date: fetched the pinned Debian bison 3.8.2 and flex
2.6.4 packages from `https://deb.debian.org/debian/pool/main/` into
`/tmp/ruix-phase3/tools/`. Their SHA-256 values match the existing pins:
bison `ce6eb1f7aad18850e32d223a68f54bcbe756d74f138c8ec5460ad9d220f4d335` and
flex `75f963765232c356d0a2fb70e780dfa9de2425aca036ec60eefb7fc98a2c905b`.
The generated `kernel-host-tools.tar` is 1,843,200 bytes. `prepare-linux-config.sh`
rebuilt `ruix-source` as
`5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3`, and the
scripts now expect this artifact from the current workspace build. It is
a local development helper hash, not a portable reproducibility claim.

The script next stopped importing its locally assembled GNU runtime archive:
it hashes to `2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c`,
not the recorded `67b72fbe9ae073231fa3769bf6bb9c163e55ebf7efc108438e1421e3dd21ec44`.
The current host's `/lib64/ld-linux-x86-64.so.2` hashes to
`438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0`, not the
recorded `c8438e4fde1934e61c88311633f00949ff645d5c04cdb8671fa3d78164d2f307`.
Both pins were subsequently refreshed: the archive regenerated twice
identically (`2280a789…e6a46c`) and the loader hash was read from the host
(`438c546d…b56e0`); the scripts, examples, and recipe origins now record the
new values as provenance for locally generated artifacts, not a portable
reproducibility claim.

Once the pinned/verified runtime and Buildroot artifacts are available and
`/usr/bin/bwrap` is installed, rerun the complete chain with:

```sh
RUIX_BOOTSTRAP_DIR=/tmp/ruix-phase3 CARGO_BUILD_JOBS=1 bootstrap/prepare-linux-kernel.sh
```

That command first builds the Linux configuration and then the kernel image;
this run demonstrated neither derivation nor a kernel image.
replace either runtime pin. The supplied staging directory also has no
`output/images/x86_64-buildroot-linux-musl_sdk-buildroot.tar.gz` or Buildroot
target outputs, so the remaining configuration imports cannot complete from
this cache. No `ruix build` command was reached. `/usr/bin/bwrap` is still
missing, so even after resolving/importing those seed artifacts the first
configuration derivation cannot execute here.

Once the pinned/verified runtime and Buildroot artifacts are available and
`/usr/bin/bwrap` is installed, rerun the complete chain with:

```sh
RUIX_BOOTSTRAP_DIR=/tmp/ruix-phase3 CARGO_BUILD_JOBS=1 bootstrap/prepare-linux-kernel.sh
```

That command first builds the Linux configuration and then the kernel image;
this run demonstrated neither derivation nor a kernel image.

## Kernel image built (2026-11-21)

With all pins refreshed and the runtime mounts corrected (musl loader also
mounted as `/lib/libc.so`; destination whitelists updated in both the IR
validator and the builder), the complete offline kernel chain ran on the host:
`bootstrap/prepare-linux-kernel.sh` with
`RUIX_BOOTSTRAP_DIR=/home/hermes/ruix-bootstrap` built the Linux
configuration, userspace headers, and the kernel image itself in namespace
sandboxes. The store output
`cxy4hqoi6r2gm2moa6suav7wam64hot353e7mxbbwrkvl7itu73q-linux-kernel-out` is a
bootable x86-64 bzImage for Linux 6.12.73, 13,607,936 bytes,
SHA-256 `a801ef57b3e7ca44083d3706b389f8d264209636a27ef1fc8690f87af99c926e`.
Buildroot 2025.02.12 was rebuilt from the pinned source on the moved staging
path: the SDK archive hashes to
`d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406` and the
target busybox to
`b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d`
(path-dependent local artifacts; pins refreshed in scripts, examples,
recipes, and the seed manifest's explicitly local SDK hash);
`output/target/lib/libc.so` reproduced `54e966cc…` exactly.

## Full core profile and live SSH session (2026-11-21)

`RUIX_BOOTSTRAP_DIR=/home/hermes/ruix-bootstrap` regeneration notes: the
uutils vendor archive was regenerated bit-exactly
(`d9221a204f5135748b0dcbd63ada4b76328c1283b826e675f73fd2724a97dac6`) from the
pinned crate with the recorded `cargo vendor --locked` + sorted-tar +
`xz -T1 -3` recipe, and the regenerated `gnu-bzip-libs.tar` pin
(`abe8e5b96cffbd4d941a05eba35c4f08eca2bba69b879618ffa4679ce2ae3acd`, twice
identical) replaced the stale pin after the host glibc update.

`bootstrap/prepare-full-core-profile.sh` completed: the core profile
(`n276jtuxghjukk2gqaivi7xvldvq3czzu2wkpgzfxlckevi35ncq-core-profile-out`)
assembled the source-built BusyBox shell, networking applets, uutils echo, and
OpenSSH 9.9p2 with OpenSSL 3.3.7, and ran `/bin/sh`, `/bin/ip link show lo`,
and `/bin/ssh -V` inside one isolated namespace.

`bootstrap/test-live-ssh.sh` then demonstrated a live SSH session in an
isolated namespace: the profile's `sshd` listened on 127.0.0.1:2222, the
profile's `ssh` client authenticated with an ed25519 key generated inside the
sandbox, and the remote command returned `ruix-live-ssh-ok`. Recorded sandbox
deviations required by the unprivileged environment (a real root system needs
none of these):

- The kernel denies `setgroups` in any unprivileged single-mapping user
  namespace, which breaks sshd's mandatory privilege-separation `initgroups`;
  the demonstration interposes `setgroups`/`initgroups` as no-ops via a small
  `LD_PRELOAD` shim compiled on the host (now committed as
  `bootstrap/setgroups-shim.c`; `test-live-ssh.sh` takes it from
  `RUIX_SETGROUPS_SHIM`), inside the sandbox only. The built ssh
  binaries are unchanged.
- The privilege-separation user is mapped to uid 0 in the sandbox passwd
  (single uid mappings cannot include uid 74), and the sandbox grants the
  payload's capabilities with `--cap-add ALL` so the privsep `chroot` into
  `/var/empty` succeeds.
- Applets are invoked as `/bin/busybox <applet>` because the profile does not
  install applet symlinks.

## Phase 4 PID 1 demonstration (2026-11-21)

`ruix-init` is a Rust executable in `ruix-supervisor`. It reads and validates a
JSON `SystemManifest`, starts the service graph, serves the existing Unix
control protocol, ignores SIGINT, and initiates reverse-order shutdown on
SIGTERM. It polls and reaps managed service leaders. The runtime contains no
Steel interpreter.

Reproduce the namespace demonstration from the repository root:

```sh
CARGO_BUILD_JOBS=1 cargo build -p ruix-supervisor -p ruix-cli
bootstrap/test-pid1-supervisor.sh
```

On this host, `unshare -Urpf --mount-proc` succeeded. The script used that
unprivileged user, PID, and mount namespace directly (not Bubblewrap), and
asserted service dependency startup order, log files, dependent shutdown and
restart via `ruix ctl`, a crash service reaching `GaveUp` after two restarts,
and reverse shutdown markers. This test did not need the setgroups shim or
capability additions described in the live SSH demonstration above. The script
signals the namespace's actual init PID, found through the `unshare` process's
children, so it exercises the PID 1 SIGTERM path.

The script also starts a service that forks a grandchild, stops that service
through `ruix ctl`, and asserts the grandchild PID no longer exists in the
namespace's `/proc`. PID 1 drains exited children with `waitpid(-1, WNOHANG)`
after reaping tracked service handles; the observed run logged adopted child
PIDs 9, 15, and 16. The assertion is expressible and passed without extra
privileges.

Store GC is available as `ruix gc --store DIR`. Since manifest package names
are not store paths, `create_generation_with_roots` records resolved output
paths in each generation's `references.json`. The store unit test creates two
generation manifests rooted at distinct output closures, verifies both survive
collection alongside an injected unreferenced output being removed, then removes
one generation root and verifies its unique output and generation object are
collected while the other generation remains listed with its closure. The
command reports each removed logical path.

Phase 4 gate demonstration and focused evidence:

- `bootstrap/test-pid1-supervisor.sh` under `unshare -Urpf --mount-proc`:
  dependency start ordering, service logs, dependent stop/restart, bounded crash
  restarts (`GaveUp`, count 2), grandchild termination/reaping, and reverse
  shutdown markers all passed.
- `cargo test -p ruix-supervisor`: failure of a prerequisite blocks dependent
  startup; restart limits and reverse shutdown order passed.
- `cargo test -p ruix-store`: two generation roots retain their reference
  closures; unreachable output collection and collection after unrooting passed.
- `cargo test -p ruix-activator`: injected activation failure is reported and
  profile selection remains on the previous generation.
- Failed derivation publication is covered by the Phase 1 workspace integration
  test (`phase1_gate`): failed builders do not register outputs. System
  generation creation checks that every package resolves to a registered,
  verified closure before it can become an activation candidate. Activation
  requires an already-created generation ID, so there is no combined
  build-and-activate command.
- `cargo check --workspace`, `RUIX_TEST_AMBIENT=secret CARGO_BUILD_JOBS=1 cargo
  test --workspace`, and `cargo fmt --all -- --check` all passed separately.

All Phase 4 checklist behaviors have demonstrated results across the namespace
script and focused tests. Failed-build protection is enforced at publication and
generation creation, and activation is a separate explicit operation; this
architecture has no single transactional build/activation command. Failed
publication, closure resolution, and activation failure are tested independently,
and activation failure preserves the prior selection.

Separate validations passed: `cargo check --workspace`,
`RUIX_TEST_AMBIENT=secret CARGO_BUILD_JOBS=1 cargo test --workspace`, and
`cargo fmt --all -- --check`.

# Development bootstrap and Phase 5 QEMU rollback evidence

## Phase 5 two-generation reboot rollback (passed 2026-11-25)

Phase 5 uses Syslinux with SeaBIOS legacy BIOS. `ruix image` assembles an MBR
image with an active 256 MiB FAT boot partition and an ext4 root partition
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
starts `steelman /etc/ruix/system.json`. An unknown `ruix_generation` falls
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
This is a **demo-only trust exception**, kept for the gates whose systems are
version 1 manifests (`test-qemu-boot.sh`, `-live`, `-daemon` and
`-installer`); `openssh-service-type` runs sshd without it. Its source is
`bootstrap/setgroups-shim.c`, compiled by the `setgroups-shim` package of
`scheme/chains/r2-system.scm`. `ruix image --ssh-shim <store path>` takes a
registered seed (checked against its hash) or a file inside a registered build
output (the output checked against its recorded content hash), installs it at
`/ruix/local/lib/setgroups-shim.so` (outside the store, so no store object is
modified) and records its store path, hash and origin in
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
Rust `steelman` as PID 1 loading the selected per-generation manifest, and
service startup. Finally, debugfs reads `first` and the exact fixture contents
from the ext4 root image.

`/var/data` is mutable data on the shared ext4 root, outside the immutable
store objects and generation manifests. Selecting an older system generation
does not restore old mutable data. The test syncs before stopping each QEMU
process; it does not test orderly guest shutdown. SSH host keys persist in this
shared root and are generated only when absent. The initramfs installs the
selected generation's `/etc` view and `steelman` applies its remaining static
files before services start, so configuration follows the selected generation
on each boot.

Repeat on a host with enough temporary space (the image is about 1.1 GiB).
Every input comes from the source-built chain; substituting it from the
signed releases needs no local build:

```sh
urls=$(gh release list --json tagName -q '.[].tagName | select(startswith("substitutes-"))' |
  sed 's|^|https://github.com/callam-graham/ruix/releases/download/|' | tr '\n' ' ')
store=$HOME/ruix-gate/store
for c in r2-system r5 r6; do
  ruix build scheme/chains/$c.scm --store "$store" \
    --substitute-urls "$urls" --trusted-keys keys/substitutes.pub
done
mkdir -p /var/tmp/ruix-phase5
TMPDIR=/var/tmp/ruix-phase5 \
RUIX_SOURCE_STORE=$store \
RUIX_PROFILE=<full-core-profile-out or core-profile-out store path> \
RUIX_KERNEL=$store/store/<linux-6.12.121-out basename>/bzImage \
RUIX_BUSYBOX=$store/store/<busybox-1.38.0-out basename>/bin/busybox \
RUIX_SETGROUPS_SHIM=$store/store/<setgroups-shim-out basename>/setgroups-shim.so \
RUIX_QEMU_INIT=$store/store/<ruix-out basename>/bin/steelman \
RUIX_IMAGE_TOOLS=<image-tools-profile-out store path> \
RUIX_QEMU_IMAGE=/var/tmp/ruix-phase5/rollback.img \
  bootstrap/test-qemu-boot.sh
```

The script requires these
variables (`RUIX_QEMU_INIT` defaults to a `steelman` built here by cargo; without `RUIX_IMAGE_TOOLS` it uses the
host's mtools, Syslinux and e2fsprogs) and exits with status 77 when a host
tool is missing. It refuses to overwrite an existing image, builds the
workspace, imports the test generations into a temporary hard-linked store
view, boots both times with a 600-second TCG timeout, prints that store's
seed inventory (it registers no seeds) and removes its staging store on
exit. Records of each run are in `docs/phase7-records/`.

## Retired SDK-era bootstrap

Phases 3–6 bootstrapped from a locally built Buildroot 2025.02.12 SDK, the
Rust 1.98.1 binary components and host-copied GNU pieces, imported as seeds
by `bootstrap/prepare-*.sh` and described by `bootstrap/seed-manifest.toml`,
with recipes in `bootstrap/examples/` and `scheme/packages/`. Phase 7 replaced
every one of them with source-built chains (`scheme/chains/`, R2–R6, see
`docs/phase7-bootstrap.md`), and R1 (2026-12-08) removed them. Their scripts,
recipes and the build logs this file used to hold (Buildroot seed build,
store-imported SDK, offline Rust and uutils builds, the first kernel image,
the live SSH session) are in git history up to commit 74618ea.

## Phase 4 PID 1 demonstration (2026-11-21)

`steelman` is a Rust executable in `ruix-supervisor`. It reads and validates a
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
capability additions the live SSH demonstration needed. The script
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

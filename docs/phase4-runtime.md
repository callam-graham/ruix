# Phase 4 activation and supervisor control

## Activation

`ruix-activator::activate` applies a validated manifest under an alternate root. It stages `/etc/passwd`, `/etc/group`, static file contents, and declared `Link` actions in a sibling directory, installs the staged `/etc`, then calls the retained-generation selector. A link target must be below `/etc/`; its source is interpreted below the selected profile, so the installed symlink follows future atomic profile selections. If preparation or selection fails, the selected profile remains (or is restored to) the previous generation and the returned error names the failed step. This staging protects the selected generation; arbitrary activation side effects are not a universal transaction.

The current account IR has a name, UID, GID, home, and shell per account and no separate group records. Activation writes one passwd entry per account and one group entry per distinct GID. A group's name is the first account name in sorted manifest order with that GID. Password fields are locked (`x`); no secrets are placed in the manifest.

## Store collection

`SystemManifest.packages` contains package identifiers, not store paths. Callers
that have built a generation use `Store::create_generation_with_roots` with a
package-ID-to-store-path map. It verifies every manifest package has exactly
one resolved root and records the sorted paths in the immutable generation's
`references.json`; the simpler `create_generation` accepts only package values
that are already logical store paths and rejects unresolved identifiers.
`ruix system import <manifest.json> --roots roots.json` accepts the same
JSON map for the CLI path; `ruix system build <os.scm>` (Phase 15,
`docs/operating-system.md`) computes it from the operating system.

`Store::gc` (`ruix gc --store DIR`) treats each symlink in `gc-roots/` as a
retained generation root, reads that generation's `references.json`, and follows
registered output reference metadata with the same integrity checks as
`ruix closure`. It deletes only unreachable published outputs and unrooted
generation objects, removing their metadata rows; it prints each collected
logical path. `Store::unroot_generation` removes a generation root, and the next
GC prunes that generation from the listing. Seeds are not collected. An
invalid/missing referenced object aborts the pass before any output is removed.

## Control socket

`ruix-supervisor::serve_control(path, supervisor)` serves one newline-terminated command per Unix stream connection:

- `status` returns one line per service with its state, restart count, and last failure.
- `start <name>` starts a service when its prerequisites are running.
- `stop <name>` stops it when no running service depends on it.

Malformed commands and engine errors return `error: <message>`. The socket is created with mode `0600`, owned by the server's effective user. `ruix-supervisor::control` is the synchronous client; `ruix ctl [--socket PATH] ...` exposes it in the CLI. `steelman` serves this socket on a dedicated thread while its main thread polls signals and reaps managed service children. After polling managed handles, it drains `waitpid(-1, WNOHANG)` and logs each adopted PID it reaps. SIGINT is ignored; SIGTERM initiates reverse-order shutdown.

## Service process ownership

`CommandSpawner` starts each service in a new process group (the child PID is
the process group ID). Children inherit that group, and stop, shutdown, or a
startup failure sends `SIGKILL` to the group before waiting for the direct
child. This provides bounded cleanup for ordinary descendant processes without
requiring cgroup delegation. It does not constrain a service that can move
itself into another process group/session; production privilege separation and
cgroup enforcement remain future work. Injectable spawners own equivalent
cleanup behavior.

## Phase 5 image assembly (first boot attempt)

The selected image boot format is Syslinux with SeaBIOS (legacy BIOS). `ruix
image <generation-id> --kernel <bzImage> --busybox <busybox> --init <steelman>
--output <disk.img> --store <store-dir>` resolves the retained generation's
`references.json`, stages its verified closure beneath `/ruix/store`, places the
manifest at `/etc/ruix/system.json`, and assembles an MBR disk with a 256 MiB FAT
boot partition and an ext4 root partition. It installs Syslinux into FAT,
copies `/usr/lib/SYSLINUX/mbr.bin` into the MBR boot-code area, and uses
`mformat`, `mcopy`, and `mke2fs -d`; no loop device, mount, or root access is
needed. The root partition defaults to 2048 MiB and can be set with
`--size-mib`; the disk also has 1 MiB alignment and the 256 MiB boot partition.
The host needs `mke2fs`, `mformat`, `mcopy`, `mdir`, `mtype`, `syslinux`, and
`/usr/lib/SYSLINUX/mbr.bin`.

For a local image-generation invocation after building `ruix` and `steelman`:

```sh
cargo build --workspace
./target/debug/ruix image <retained-generation-id> \
  --store .ruix \
  --kernel /home/hermes/ruix-bootstrap/linux-kernel-out/bzImage \
  --busybox <profile-busybox> \
  --init ./target/debug/steelman \
  --output ./ruix-disk.img
```

The minimal initramfs mounts proc/sys/devtmpfs, runs mdev, raises loopback,
scans sd/vd/hd block devices for the ext4 manifest, mounts the matching root
read-write, prints a discovery marker, and invokes `switch_root` with the
manifest path. It includes the profile's musl loader for the dynamically linked
bootstrap BusyBox. The layout test verifies the MBR signature and partition
types, Syslinux files on FAT, and the manifest/kernel/initramfs/PID 1 files on
ext4.

`bootstrap/test-qemu-boot.sh` imports a JSON manifest and resolved profile root
into a temporary store view, builds the image, and starts QEMU with SeaBIOS,
IDE disk, serial stdio, and a timeout. It selects KVM when `/dev/kvm` exists;
otherwise it uses multi-threaded TCG with a 600-second limit. This LXC has no
`/dev/kvm`. On 2026-11-21 the first actual image command failed with `No such
file or directory` before QEMU launched; the boot assertions have not passed.
The script checks initramfs manifest discovery, PID 1 manifest loading,
supervisor/control-socket startup output, and a shell-service marker written to
the serial console. It does not yet connect to the control socket from the host.
An SSH-in-QEMU demonstration would expose a guest network port, prove the
supervised SSH service and user login end to end, and allow an external
`ruix ctl` request; that is deferred to the next run. No two-generation rollback
gate was attempted.

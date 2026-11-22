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
`ruix system build ... --roots roots.json` accepts the same JSON map for the
CLI path.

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

Malformed commands and engine errors return `error: <message>`. The socket is created with mode `0600`, owned by the server's effective user. `ruix-supervisor::control` is the synchronous client; `ruix ctl [--socket PATH] ...` exposes it in the CLI. `ruix-init` serves this socket on a dedicated thread while its main thread polls signals and reaps managed service children. After polling managed handles, it drains `waitpid(-1, WNOHANG)` and logs each adopted PID it reaps. SIGINT is ignored; SIGTERM initiates reverse-order shutdown.

## Service process ownership

`CommandSpawner` starts each service in a new process group (the child PID is
the process group ID). Children inherit that group, and stop, shutdown, or a
startup failure sends `SIGKILL` to the group before waiting for the direct
child. This provides bounded cleanup for ordinary descendant processes without
requiring cgroup delegation. It does not constrain a service that can move
itself into another process group/session; production privilege separation and
cgroup enforcement remain future work. Injectable spawners own equivalent
cleanup behavior.

## Phase 5 image assembly (first slice)

The selected image boot format is Syslinux with SeaBIOS (legacy BIOS). `ruix
image <generation-id> --kernel <bzImage> --busybox <busybox> --init <ruix-init>
--output <root.ext4> --store <store-dir>` resolves the retained generation's
`references.json`, stages its verified closure beneath `/ruix/store`, places the
manifest at `/etc/ruix/system.json`, and populates ext4 using `mke2fs -d`. It
also writes `/boot/vmlinuz`, `/boot/initramfs.cpio.gz`, and
`/boot/syslinux.cfg`. No loop device, mount, or root access is needed. The image
size defaults to 2048 MiB and can be set with `--size-mib`.

For a local image-generation invocation after building `ruix` and `ruix-init`:

```sh
cargo build --workspace
./target/debug/ruix image <retained-generation-id> \
  --store .ruix \
  --kernel /home/hermes/ruix-bootstrap/linux-kernel-out/bzImage \
  --busybox <profile-busybox> \
  --init ./target/debug/ruix-init \
  --output ./ruix-root.ext4
```

The kernel argument must name the extracted bzImage from the staged Linux output;
use `find /home/hermes/ruix-bootstrap -type f -name bzImage` to locate it.
This slice emits configuration but does not install a Syslinux MBR/boot sector:
Syslinux/extlinux installer tools are absent. The minimal initramfs mounts
proc/sys/devtmpfs, runs mdev, raises loopback, scans sd/vd/hd block devices for
the ext4 manifest, mounts the matching root read-write, and invokes
`switch_root` with the manifest path. BusyBox must be usable in the initramfs (a static build is
recommended). No QEMU boot has been attempted; this is not yet a bootable-image
claim or the Phase 5 gate.

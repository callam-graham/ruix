# Live systems: reconfigure, deploy, install and the shared store

Roadmap Phase 11. It covers changing a running ruix machine without a
reboot, deploying to one over SSH, installing onto a disk, and sharing one
store among the machine's users.

## The machine's store

`ruix image` writes a real store at `/ruix` on the machine:
- the closure of every generation, with its metadata (`metadata.sqlite`);
- the generations themselves, as GC roots.

With `--ruix <static ruix>`, it also installs the CLI as `/sbin/ruix`. On
the machine, `/ruix/store/...` paths are real, so `ruix --store /ruix` (the
default for the system commands) works directly.

A static `ruix` needs `x86_64-linux-musl-gcc` for its C dependencies
(SQLite, zstd, xz):

```sh
RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-musl -p ruix-cli
```

## `ruix system switch`

```sh
ruix system switch <generation> [--store /ruix] [--root /] [--socket /run/ruix/ctl.sock]
                   [--no-bootloader] [--no-reload]
```

This activates a generation already in the machine's store. Run it as
root:

1. It writes the generation's root view (`/ruix/generations/<id>`).
2. It installs the view's `/etc` files as the initramfs does at boot, and
   points `/ruix/current` at the generation.
3. It asks `ruix-init` to `reload /etc/ruix/system.json`.

The reload compares the new services with the running ones:
- Unchanged services keep running, including their processes.
- Removed or changed services are stopped, along with every running
  service that requires one.
- Every service of the new generation that is not running is started in
  dependency order.

If a service fails to start, `ruix-init` stops the services it started and
restores and restarts the previous ones. `switch` then restores the
previous `/etc` and `/ruix/current`, so the old generation keeps running
and the command fails.

On success, the generation becomes the boot default. ruix mounts the boot
partition (the first partition of the root file system's disk), adds a
Syslinux entry if needed and sets `DEFAULT`.

**Kernels.** A generation can name its kernel in its manifest's
provenance (`"kernel": "/ruix/store/<linux>/bzImage"`, with the kernel
package among its packages). `switch` then copies that kernel to the boot
partition as `vmlinuz-<first 12 characters of the generation ID>`, and the
generation's entry boots it. So a kernel change takes effect at the next
reboot without rebuilding the image. The kernel is checked before anything
changes. Generations without a kernel boot the image's `/vmlinuz`.

`ruix-init`'s control socket accepts `reload <manifest>` (root only, mode
0600). It also writes the manifest's static files. Then
`ruix ctl --socket /run/ruix/ctl.sock status` shows the result.

## `ruix deploy`

```sh
ruix deploy <generation> --target root@host --secret-key <file> [--port N]
            [--identity <ssh key>] [--ssh-option <option>]... [--store <dir>]
            [--remote-ruix /sbin/ruix] [--no-switch]
```

This runs on the machine that built the generation, as `guix deploy`
does:

1. **Find what's missing.** `ssh host ruix store missing` lists the
   generation's closure paths the target neither has nor can substitute
   from its own `/etc/ruix/substitutes`.
2. **Pack the missing paths** as substitutes signed with `--secret-key`
   (made with `ruix substitute-key generate`).
3. **Send them.** The archives go, with the manifest, its package roots
   and the closure list, to `ssh host ruix system receive --switch`.

The target adds the paths with the same checks as substitution. The
signature must be from a key in `/etc/ruix/authorized-keys` or in its
substitutes file, and every content hash must match, references first.
Then it creates the generation and switches to it. As with Guix's
`guix archive --authorize`, the target must already trust the deploying
key.

## Boot files in provenance

`ruix image` takes its `--kernel`, `--busybox` (for the initramfs),
`--tools` and `--ssh-shim` from the default generation's provenance when
they are not given (`kernel`, `initrd-busybox`, `image-tools`,
`ssh-shim`). On a ruix machine, `--init` defaults to `/sbin/ruix-init`.

## Installing

An installer is an ordinary ruix image. Its generation carries what
installing needs:
- the kernel;
- BusyBox;
- the image tools (`scheme/chains/r6.scm`);
- the SSH shim, if used.

The image also holds the target generation (`ruix image <installer>
<target>`). On the running installer, `ruix image` writes the target onto
a disk with the store's tools. It writes a block device in place and
refuses one that is too small:

```sh
ruix image <target> --store /ruix --kernel /ruix/store/<linux>/bzImage \
  --busybox /ruix/store/<busybox>/bin/busybox --init /sbin/ruix-init \
  --ruix /sbin/ruix --tools /ruix/store/<image-tools-profile> --output /dev/sdb
```

`ruix system install [<generation> <disk>] [--size-mib N] [--yes]` does
that with the defaults above, sizing the root file system to the disk. It
refuses the disk holding the running system, and asks you to type the
disk's path before erasing it, unless `--yes`. Run on a terminal with no
arguments, it lists the store's generations and the machine's disks and
asks for both.

## The shared store: `ruix daemon`

`ruix daemon [--store /ruix] [--socket /ruix/var/daemon.sock]
[--substitutes /etc/ruix/substitutes]` runs as root, usually as a
service. It owns the store, and users reach it through the socket
(mode 0666; it identifies them by `SO_PEERCRED`). It accepts four
requests:

- **`build`:** the client evaluates its recipes and sends the plan. The
  daemon builds it in the sandbox, substituting only from root's servers
  and with root's trusted keys. Clients cannot name servers or keys. So
  every store object comes from one of two places: a build of a plan, or
  a download the daemon verified itself (sources by SHA-256, substitutes
  by trusted signature and content hash). One user cannot place an output
  that another user will run.
- **`add-root` / `remove-root`:** GC roots named `user-<uid>-<name>`. A user
  can only name their own.
- **`profile-dir`:** creates `/ruix/var/profiles/per-user/<user>`, owned by
  the user.
- **`info`:** reports the store's directory.

The daemon opens the store per request, so root's `ruix gc --store /ruix`
can run between requests.

When the socket answers and no `--store` is given, `ruix install`,
`upgrade`, `remove`, `shell` and `pack` use the daemon. They read the
store directly (read-only), and profiles live in the per-user directory.
On a ruix machine the store is real, so a profile's
`current/bin/<program>` runs directly. Without a daemon, or with
`--store`, they use a store of their own, as in Phase 10.

`ruix delete-generations [<n>...] [--profile NAME]` deletes the named
profile generations, or every one but the current, and removes their GC
roots (through the daemon for a shared store), so `ruix gc` can collect
what only they kept.

**Not yet:**
- **Separate build accounts** (Guix's `guixbuild` users). The daemon
  runs builds in the same sandbox `ruix build` uses, as root inside its
  user namespace. Testing build accounts on a ruix machine needs
  Bubblewrap in the system and a kernel with unprivileged user
  namespaces; neither is in the image yet.
- **`ruix gc` through the daemon** on a user's behalf.

## Gates

| Script | Checks |
|---|---|
| `bootstrap/test-qemu-live.sh` | A deploy over SSH that sends a store object the machine lacks. A live service change with unchanged services kept, on the same boot. A failed activation that leaves the running generation in place. After a reboot, the deployed generation boots with its own kernel file, which the switch installed |
| `bootstrap/test-qemu-daemon.sh` | Two users install through the daemon. The output is stored once, and their per-user profiles run natively. Planted unsigned and untrusted-signed substitutes are refused. Users cannot write or open the store, or choose substitutes. GC keeps both users' generations |
| `bootstrap/test-qemu-installer.sh` | `ruix system install` refuses without confirmation, then writes the target generation (boot files from its provenance) to a second disk, which boots on its own |

`cargo test -p ruix-supervisor` covers reconfiguration and rollback, and
`cargo test -p ruix-cli --test phase11_daemon` covers the daemon without
root.

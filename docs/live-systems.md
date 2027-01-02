# Live systems: reconfigure, deploy, install and the shared store

Roadmap Phase 11. It covers changing a running ruix machine without a
reboot, deploying to one over SSH, installing onto a disk, and sharing one
store among the machine's users.

Generations come from an `operating-system` (Phase 15, `ruix system build`;
see `docs/operating-system.md`) or from a manifest (`ruix system import`).
`ruix deploy --secrets <dir>` also sends the system's secrets into the
target's RAM-only `/run/secrets`.

## The machine's store

`ruix image` writes a real store at `/ruix` on the machine:
- the closure of every generation, with its metadata (`metadata.sqlite`);
- the generations themselves, as GC roots.

With `--ruix <static ruix>`, it also installs the CLI as `/sbin/ruix`. On
the machine, `/ruix/store/...` paths are real, so `ruix --store /ruix` (the
default for the system commands) works directly.

**Store maintenance (Phase 14).**
- `ruix store verify [--repair]` checks every output against its content hash and every seed against its pinned SHA-256.
- With `--repair`, a corrupt or missing output is replaced by a trusted substitute with the same content hash, and a seed is fetched again from its recorded origins or the source mirrors.
- On a daemon's store, repair goes through the daemon.
- `ruix log <path|derivation>` prints a build's kept log.
- A substitutes file may name **source mirrors** (`source-mirror = <template>` with `{sha256}` and `{prefix}`). ruix's own:
  ```
  source-mirror = https://github.com/callam-graham/ruix/releases/download/sources-{prefix}/{sha256}
  ```

A static `ruix` needs `x86_64-linux-musl-gcc` for its C dependencies
(SQLite, zstd, xz, and aws-lc for TLS):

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
3. It asks `steelman` to `reload /etc/ruix/system.json`.

The reload compares the new services with the running ones:
- Unchanged services keep running, including their processes.
- Removed or changed services are stopped, along with every running
  service that requires one.
- Every service of the new generation that is not running is started in
  dependency order.

If a service fails to start, `steelman` stops the services it started and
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
changes. Generations without a kernel boot the image's `/vmlinuz`. A
generation's CPU microcode (`microcode` in its provenance) is copied and
booted the same way.

`steelman`'s control socket accepts `reload <manifest>` (root only, mode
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
`ssh-shim`). On a ruix machine, `--init` defaults to `/sbin/steelman`.

## Installing

An installer is an ordinary ruix image. Its generation carries what
installing needs:
- the kernel;
- BusyBox;
- the image tools (`scheme/chains/r6.scm`);
- the SSH shim, if used (only the demonstration gates use it).

The image also holds the target generation (`ruix image <installer>
<target>`). On the running installer, `ruix image` writes the target onto
a disk with the store's tools. It writes a block device in place and
refuses one that is too small:

```sh
ruix image <target> --store /ruix --kernel /ruix/store/<linux>/bzImage \
  --busybox /ruix/store/<busybox>/bin/busybox --init /sbin/steelman \
  --ruix /sbin/ruix --tools /ruix/store/<image-tools-profile> --output /dev/sdb
```

`ruix system install [<generation> <disk>] [--size-mib N] [--yes]` does
that with the defaults above, sizing the root file system to the disk. It
refuses the disk holding the running system, and asks you to type the
disk's path before erasing it, unless `--yes`. Run on a terminal with no
arguments, it lists the store's generations and the machine's disks and
asks for both.

## The shared store: `ruix daemon`

```
ruix daemon [--store /ruix] [--socket /ruix/var/daemon.sock]
            [--substitutes /etc/ruix/substitutes] [--user ruix-daemon]
            [--max-silent-time 3600] [--timeout 0] [--bwrap /usr/bin/bwrap]
```

The daemon usually runs as a service.

**Accounts (Phase 14).** Started as root, the daemon:
- hands the store to an unprivileged account (`--user`, default `ruix-daemon`; `--user root` keeps the old behaviour);
- binds its socket (mode 0666);
- forks.

The child drops to that account for good and serves every request, so builds, downloads and unpacking never run as root. The parent stays root for one job only: creating a user's per-user profile directory, owned by that user, when the child asks.

Root itself may not write a store another account owns (`Store::open` refuses). So, as root on a ruix machine, these go through the daemon:
- `ruix gc --store /ruix`;
- `ruix root add|remove`;
- `ruix system import`;
- `ruix system build`;
- `ruix system receive`, which hands its unpacked deployment to the daemon's account.

**Connections.** A client keeps one connection open, and sends one JSON request per line. The daemon identifies the user by `SO_PEERCRED`. Requests:

- **`build`:** the client evaluates its recipes and sends the plan. The daemon builds it in the sandbox, substituting only from its own configured servers and keys. Clients cannot name servers or keys.
  - So every store object comes from one of two places: a build of a plan, or a download the daemon verified itself (sources by SHA-256, substitutes by trusted signature and content hash). One user cannot place an output that another user will run.
  - The plan's root outputs become the connection's **temporary roots**. GC keeps them while the connection is open, so `ruix install` builds and then adds its root with no window for GC.
  - A client may ask for tighter time limits (`max_silent_time`, `timeout`) than the daemon's, and for `keep_going`.
  - A client that disconnects cancels its build.
- **`add-root` / `remove-root`:** GC roots named `user-<uid>-<name>`. A user can only name their own.
- **`profile-dir`:** creates `/ruix/var/profiles/per-user/<user>`, owned by the user.
- **`processes`:** the open connections, with their users and what they are doing (`ruix processes`).
- **`info`:** the store's directory and owner.
- **Root or the store's owner only:**
  - `gc` (which keeps every open connection's temporary roots);
  - `system-root`;
  - `create-generation`;
  - `import`, which adds a deployment's signed paths from a directory and creates its generation.

Store operations run one at a time.

**Builds and logs.** Builds are killed after `--max-silent-time` seconds without output (default 3600) or `--timeout` seconds in total (default none). Every build's output is kept in `<store>/logs/<derivation>.log` (`ruix log <path|derivation>`), and GC deletes the logs of collected derivations.

**Clients.** When the socket answers and no `--store` is given, `ruix install`, `upgrade`, `remove`, `shell` and `pack` use the daemon.
- They read the store directly (read-only), and profiles live in the per-user directory.
- On a ruix machine the store is real, so a profile's `current/bin/<program>` runs directly.
- Without a daemon, or with `--store`, they use a store of their own, as in Phase 10.

`ruix delete-generations [<n>...] [--profile NAME]` deletes the named profile generations, or every one but the current, and removes their GC roots (through the daemon for a shared store), so `ruix gc` can collect what only they kept.

**Not yet:**
- Sandboxed builds on a ruix machine need Bubblewrap in the system and a kernel with unprivileged user namespaces. Neither is in the image yet (Phase 14), so the QEMU gate builds only through built-in steps, which run in the daemon itself.
- Concurrent builds: store operations are serialized.

## Gates

| Script | Checks |
|---|---|
| `bootstrap/test-qemu-live.sh` | A deploy over SSH that sends a store object the machine lacks. A live service change with unchanged services kept, on the same boot. A failed activation that leaves the running generation in place. After a reboot, the deployed generation boots with its own kernel file, which the switch installed |
| `bootstrap/test-qemu-daemon.sh` | The daemon serves as `ruix-daemon`, which owns the store, with only its helper running as root. Root cannot write the store directly. Two users install through the daemon. The output is stored once, and their per-user profiles run natively. Planted unsigned and untrusted-signed substitutes are refused. Users cannot write or open the store, or choose substitutes. GC keeps both users' generations |
| `bootstrap/test-qemu-installer.sh` | `ruix system install` refuses without confirmation, then writes the target generation (boot files from its provenance) to a second disk, which boots on its own |

`cargo test -p ruix-supervisor` covers reconfiguration and rollback, and
`cargo test -p ruix-cli --test phase11_daemon` covers the daemon without
root.

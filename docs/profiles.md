# User profiles, shells and packs

Roadmap Phase 10: package management for ordinary users, without root.

## Packages and the user's store

A **package** is a root of a recipe module: `<module.scm>` names every
root of the module, and `<module.scm>:<root>` names one (for example
`scheme/chains/system-x86_64.scm:busybox-1.37.0`). Modules come from a
path, or from a pulled channel with `--channel <name>` (`docs/channels.md`).
A root can be named without its version (`...:busybox`). Only the
derivations that root needs are built or substituted.

Each user has their own store: by default `<state>/store` (the state
directory is `$RUIX_STATE_DIR`, else `$XDG_STATE_HOME/ruix`, else
`~/.local/state/ruix`), or `--store <dir>`. Builds and substitutes go
there; `ruix build` reads the same `<config>/substitutes`.

Store outputs refer to each other by their logical `/ruix/store/...`
paths. On a host without `/ruix/store`, programs see the user's store
there through `ruix shell`, which uses an unprivileged Bubblewrap
namespace, so no root access is needed.

## Profiles

```sh
ruix install <package>... [--channel <name>] [--profile <name>] [--store <dir>]
ruix upgrade [<name>...] [--profile <name>]
ruix remove <name>... [--profile <name>]
ruix list-generations [--profile <name>]
ruix roll-back [--profile <name>]
ruix switch-generation <n> [--profile <name>]
```

- **`install`** builds or substitutes the packages and records a new
  generation. The profile is `default` unless `--profile` says otherwise.
  Installing a package replaces any installed package with the same name
  or the same name without its version.
- **`upgrade`** evaluates each package's module again (a channel module in
  the current pull generation, a path module from its file) and records a
  new generation if any output changed. If the root's name changed with a
  new version, the root with the same name without its version is used.
- **`remove`** takes package names, with or without their version.
- **`roll-back`** and **`switch-generation`** switch between generations.
  Every generation keeps its packages: they are GC roots of the store
  (`profile-<profile>-<n>-<i>`), so `ruix gc` keeps them.

```text
<state>/profiles/<profile>/<n>/        union of generation n: directories,
                                       and symlinks to /ruix/store/...
<state>/profiles/<profile>/<n>.json    manifest (ruix-profile-v1): store,
                                       packages (name, output, path,
                                       module, channel)
<state>/profiles/<profile>/current -> <n>
```

A generation's union is built from its packages' output trees, like Guix
profiles: real directories, and a symlink to each file at its logical
store path. Two packages with the same file are a collision, and the
install is refused.

## `ruix shell`

```sh
ruix shell [<package>...] [--channel <name>] [--profile <name>]
           [--container [--network]] [-- <command>...]
```

Runs the command (by default `sh`) with the packages, the profile's
packages, or both, at `/ruix/profile`, and `/ruix/profile/bin` first on
`PATH`.

- **Without `--container`,** the host's file system and environment stay
  visible, and the user's store appears at `/ruix/store`.
- **With `--container`,** the command sees only:
  - the store objects in the packages' closure;
  - the profile, at `/ruix/profile`, also linked from `/bin`, `/sbin` and
    `/lib` when the profile has them (so `#!/bin/sh` and the musl loader
    `/lib/ld-musl-x86_64.so.1` work);
  - the current directory (shared, as in Guix);
  - a private `/tmp`, `/proc` and `/dev`.

  It has its own PID, IPC, UTS and network namespaces, with no network
  unless `--network`. Its environment is reset to `PATH`, `HOME=/tmp`,
  `RUIX_PROFILE` and `TERM`.

Dynamically linked musl programs (such as the system BusyBox) need the
musl loader at `/lib/ld-musl-x86_64.so.1`, so on a glibc host they run in
`--container` shells, or in a shell whose profile provides that loader.

## `ruix pack`

```sh
ruix pack [<package>...] [--channel <name>] [--profile <name>] --output <file>
          [--format tarball|oci] [--symlink <path>=<profile path>]...
          [--entry-point <profile path>] [--tag <name:tag>]
```

Both formats hold the same file system:
- `ruix/store/<object>` for the closure;
- the union at `ruix/profile`;
- the symlinks. By default these are `/bin`, `/sbin` and `/lib` pointing
  to the profile's when it has them; `--symlink /usr/bin/env=bin/env`
  adds others, as Guix's `-S` does.

Entries are sorted, owned by root and dated 1970-01-01T00:00:01Z, so the
same packages pack to the same bytes.

- **`tarball`** is that file system, to unpack at `/`. It is not
  relocatable: programs refer to `/ruix/store`.
- **`oci`** is an OCI image layout tarball with that file system as its
  only (uncompressed) layer. It also includes Docker's `manifest.json`, so
  both `podman load -i` and `docker load -i` accept it. `PATH` is
  `/ruix/profile/bin:/ruix/profile/sbin:/bin:/sbin`, and `--entry-point`
  sets the entry point (a profile path).

## Not yet

- **`ruix home`** (declarative per-user configuration) is still to come.
- **Relocatable packs**, which Guix makes with its `-R` wrappers.

Deleting old generations (`ruix delete-generations`, Phase 12) and a
shared store for several users (`ruix daemon`, Phase 11, in
[live systems](live-systems.md)) have since been added. See
[the Guix comparison](guix-comparison.md) for what profiles still lack.

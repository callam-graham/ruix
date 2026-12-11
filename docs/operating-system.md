# Operating systems and services (Phase 15)

A ruix machine is declared as an `operating-system` in Steel, modelled on
Guix's (`gnu/system.scm`, `gnu/services.scm`). `ruix system build` lowers it
to a version 2 system manifest, builds (or substitutes) every package it
refers to, and creates the generation that `ruix image`, `ruix system switch`
and `ruix deploy` use.

```scheme
(import "../lib/linux-x86_64.scm")
(import "../lib/image-tools.scm")
(import "../lib/services/openssh.scm")

(operating-system
  (host-name "example")
  (timezone "UTC")
  (kernel "linux-6.12.121")
  (kernel-arguments (list "quiet"))
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions linux-x86_64 image-tools)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")
                      (file-system "/var/cache" "tmpfs" "tmpfs"
                                   (mount-options "size=64m") (create-mount-point))))
  (substitutes (list "https://example.org/substitutes") (list "<name>:mldsa65-ed25519:<key>"))
  (authorized-keys (list "<deploy key>"))
  (services (list (service openssh-service-type
                           (openssh-configuration "core-profile" "setgroups-shim"
                                                  (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAA..."))))))
```

```sh
ruix system build scheme/systems/example.scm --store DIR       # prints the generation ID
ruix image <generation> --store DIR --init <steelman> --ruix <ruix> --output disk.img
ruix deploy <generation> --target root@host --secret-key <key> --secrets <dir>
```

Entry files live in a channel's `scheme/systems/`; `ruix check-recipes`
evaluates them. `scheme/systems/example.scm` is this channel's example; the
private ruix-homelab channel's `scheme/systems/homelab.scm` is a real one.

## Fields

| Field | Meaning |
|---|---|
| `host-name` (required) | set by `steelman` at boot; `/etc/hostname`, `/etc/hosts`; the manifest's name |
| `timezone`, `locale` | `/etc/timezone`; `TZ` and `LANG` in every service's environment unless it sets them |
| `kernel` | a package with `bzImage` |
| `kernel-arguments` | appended to the generation's boot entry |
| `initrd` | a BusyBox package for the initramfs |
| `bootloader` | `(syslinux-bootloader <image tools profile>)` |
| `file-systems` | mounted by `steelman` at boot, parents first, and unmounted at shutdown; `/` must be `LABEL=RUIXROOT` ext4 (the initramfs mounts it) |
| `swap-devices` | paths or `LABEL=` of swap areas |
| `users`, `groups` | `(user-account name uid group home [(shell ...)] [(supplementary-groups ...)])`, `(user-group name gid)` |
| `packages` | the system profile (one profile package for now) |
| `definitions` | the package declarations the system may refer to |
| `substitutes` | `/etc/ruix/substitutes`: URLs and trusted keys |
| `authorized-keys` | `/etc/ruix/authorized-keys`: keys deployments may be signed with |
| `services` | the services (below) |

Mapped devices (LUKS) are not supported yet; they come with UEFI and
encrypted disks.

Packages are referred to by name. `(file-append "cyhm-1.0.0" "/bin/cyhm")`
and `(package-output "openssl-3.5.10" "out")` become store paths when the
system is evaluated (derivations are input-addressed, so the path is known
before anything is built). Every referenced output is one of the
generation's packages, so it is a GC root.

## Services

As in Guix, a service is a service type and a value. A type lists the types
it extends, each with a procedure computing its contribution from the
service's value, and says how contributions to it are composed and how they
extend its value:

```scheme
(define app-service-type
  (service-type
   "app"
   (list (service-extension steelman-root-service-type
           (lambda (port) (list (steelman-service "app" (list (file-append "app" "/bin/app") port)
                                  (user "app") (writable-paths "/var/lib/app")))))
         (service-extension account-service-type
           (lambda (port) (list (user-group "app" 900) (user-account "app" 900 "app" "/var/lib/app"))))
         (service-extension activation-service-type
           (lambda (port) (list (create-directory "/var/lib/app" 448 (owner "app") (group "app"))))))
   (lambda (ports) (car ports))      ; compose contributions to "app"
   (lambda (port extra) extra)       ; extend its value with them
   "8080"))                          ; default value

(services (list (service app-service-type)
                (simple-service "port" app-service-type "9090")))
```

The fold ends at the root types, which become the manifest:

| Root type | Records |
|---|---|
| `steelman-root-service-type` | `steelman-service` |
| `account-service-type` | `user-account`, `user-group` |
| `etc-service-type` | `(etc-file path text)` under `/etc` |
| `activation-service-type` | `(create-directory path mode [(owner ..)] [(group ..)])`, `(activation-link source target)`, `(activation-program name argv)` |
| `secret-service-type` | `(secret path owner group mode)` |
| `provenance-service-type` | `(provenance-entry key value)` |

Identical records from several services are merged; conflicting ones are an
error. Account IDs are explicit (see `docs/design-decisions.md`).

`(steelman-service name command options...)`, a supervised process:

| Option | |
|---|---|
| `(user "name")` | **required**: there is no default; root only as `(user "root")` |
| `(group "name")` | default: the user's name |
| `(requirement "svc" ...)` | services started first (and stopped after) |
| `(environment-variables (list (list "K" "V") ...))` | |
| `(writable-paths "/path" ...)` | writable inside the sandbox (must exist: create them in activation) |
| `(capabilities "net_bind_service" ...)` | kept capabilities (bounding, permitted, effective, ambient) |
| `(secrets "/run/secrets/..." ...)` | the service starts only once these exist |
| `(directory "/path")` | working directory |
| `(respawn-limit n)` | default 3 |
| `(actions (service-action "name" argv ...) ...)` | `ruix ctl action <service> <name>` |
| `(no-sandbox)` | run without the sandbox |

The sandbox: a private mount namespace in which the file system is read-only
except the writable paths, a fresh `/tmp` and `/dev/shm`, an empty
capability bounding set apart from the kept capabilities, and
`no_new_privs`. Devices stay usable. The service then runs as its account
and groups.

The ruix channel's service types: `openssh-service-type`
(`scheme/lib/services/openssh.scm`; post-quantum host key and key exchange
by default) and `cyhm-service-type` (`scheme/lib/services/cyhm.scm`).

## Secrets

`(secret "/run/secrets/cyhm/token" "cyhm" "cyhm" 256)` declares a file; the
manifest holds only its path, owner, group and mode (which may not give
other accounts access). Its contents never enter the store. `ruix deploy
<generation> --secrets <dir>` reads `<dir>/cyhm/token` and sends it over SSH
to `ruix secrets install`, which writes it into `/run/secrets`: a ramfs
mounted by `steelman` at boot (RAM only, never swapped), directories mode
0711. A reboot clears them; services needing them wait (`ruix ctl status`
says which secret is missing) until the next deploy.

## steelman

At boot `steelman` mounts a tmpfs `/run` and the ramfs `/run/secrets`, sets
the host name, mounts the file systems and swap, writes the static files,
runs activation (also on every `reload`) and starts the services in
dependency order.

The control socket (`ruix ctl`, root only): `status`, `start`, `stop`,
`restart <service>`, `action <service> <action>`, `reload <manifest>`,
`poweroff`, `reboot`, `halt`, `suspend`. BusyBox's signals work too:
SIGTERM and Ctrl-Alt-Del reboot, SIGUSR2 powers off, SIGUSR1 halts.

Stopping the machine stops the services in reverse dependency order, then
every other process (SIGTERM, five seconds, SIGKILL), turns swap off,
unmounts the file systems (children first), remounts `/` read-only, syncs
and powers off, reboots or halts. `suspend` syncs and writes `mem` to
`/sys/power/state`.

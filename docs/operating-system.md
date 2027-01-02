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
  (packages (list "base-profile"))
  (definitions linux-x86_64 image-tools)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")
                      (file-system "/var/cache" "tmpfs" "tmpfs"
                                   (mount-options "size=64m") (create-mount-point))))
  (substitutes (list "https://example.org/substitutes") (list "<name>:mldsa65-ed25519:<key>"))
  (authorized-keys (list "<deploy key>"))
  (services (list (service openssh-service-type
                           (openssh-configuration "base-profile"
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
| `microcode` | CPU microcode packages, `(list "amd-microcode-20261124" "intel-microcode-20261110")`, loaded by the kernel at the start of boot ([Hardware and boot](manual/src/hardware.md)) |
| `initrd` | a BusyBox package for the initramfs (the running system does not use it) |
| `bootloader` | `(syslinux-bootloader <image tools profile>)` |
| `file-systems` | mounted by `steelman` at boot, parents first, and unmounted at shutdown; `/` must be `LABEL=RUIXROOT` ext4 (the initramfs mounts it). Options: `(mount-options ...)`, `(create-mount-point)`, `(check-with (file-append "e2fsprogs-1.47.4" "/sbin/e2fsck"))` to run `<checker> -p <device>` first (errors it cannot fix leave the file system unmounted) |
| `swap-devices` | paths or `LABEL=` of swap areas |
| `service-log-rotation` | `(service-log-rotation size keep)`: rotate each service's log at `size` bytes, keeping `keep` old logs (default 1 MiB and 3) |
| `users`, `groups` | `(user-account name uid group home [(shell ...)] [(supplementary-groups ...)] [(password "$6$...")])`, `(user-group name gid)`; see Passwords below |
| `packages` | the system profile (one profile package for now) |
| `definitions` | the package declarations the system may refer to |
| `substitutes` | `/etc/ruix/substitutes`: URLs and trusted keys |
| `authorized-keys` | `/etc/ruix/authorized-keys`: keys deployments may be signed with |
| `services` | the services (below) |

Mapped devices (LUKS) are not supported yet; they come with UEFI and
encrypted disks.

### Passwords

Accounts have no password unless one is given: their `/etc/shadow` entry
is `*`, and they log in with SSH keys. `(password "<hash>")` gives an
account an initial password as a crypt(3) hash (`openssl passwd -6`, or
`mkpasswd -m yescrypt`). The hash is in the store, readable by every user
of the machine, so change the password with `passwd` after the first
login: root with `passwd <name>`, and people their own with
`/run/privileged/bin/passwd` when the system has
`(service account-programs-service-type)` (`scheme/lib/services/accounts.scm`,
with `accounts` from `scheme/lib/accounts.scm` in the definitions): `passwd`
from shadow-rs and `su` from sudo-rs, both checking passwords through PAM,
copied there set-user-ID root at activation (`steelman` mounts
`/run/privileged` without nosuid). A password set on the machine is kept: activation (`ruix system
switch`, `ruix deploy`) and every boot keep the running system's hash for
each account that still exists, as Guix does, so the declared one is only
the initial password. Graphical logins (greetd) need one.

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
| `etc-service-type` | `(etc-file path text [mode])` under `/etc`; mode 420 (0644) by default, 493 (0755) for scripts |
| `activation-service-type` | `(create-directory path mode [(owner ..)] [(group ..)])`, `(activation-link source target)`, `(activation-program name argv)` |
| `secret-service-type` | `(secret path owner group mode)` |
| `provenance-service-type` | `(provenance-entry key value)` |

Identical records from several services are merged; conflicting ones are an
error. Account IDs are explicit (see `docs/design-decisions.md`).

`(steelman-service name command options...)`, a supervised process:

| Option | |
|---|---|
| `(user "name")` | **required**: there is no default; root only as `(user "root")` |
| `(group "name")` | default: the user's primary group |
| `(requirement "svc" ...)` | services started first (and stopped after) |
| `(environment-variables (list (list "K" "V") ...))` | |
| `(writable-paths "/path" ...)` | writable inside the sandbox (must exist: create them in activation) |
| `(capabilities "net_bind_service" ...)` | kept capabilities (bounding, permitted, effective, ambient) |
| `(secrets "/run/secrets/..." ...)` | the service starts only once these exist |
| `(directory "/path")` | working directory |
| `(respawn-limit n)` | default 3 |
| `(actions (service-action "name" argv ...) ...)` | `ruix ctl action <service> <name>` |
| `(one-shot)` | runs to completion (for up to two minutes); it is up once it exits successfully, like network configuration |
| `(stop-command argv ...)` | a one-shot service's undo, run when it is stopped |
| `(no-sandbox)` | run without the sandbox |
| `(container option ...)` | run as a container (below) |

The sandbox: a private mount namespace in which the file system is read-only
except the writable paths, a fresh `/tmp` and `/dev/shm`, an empty
capability bounding set apart from the kept capabilities, and
`no_new_privs`. Devices stay usable. The service then runs as its account
and groups.

### Containers

`(container ...)` makes the sandbox a container (Phase 22), as strict as
`guix shell --container`:

- its own mount, PID, IPC, UTS (host name: the service's name) and cgroup
  namespaces, and its own network namespace with only a loopback interface
  unless `(host-network)`;
- a root file system holding only the run-time closure of the store paths
  the service names (`ruix system build` records it in the manifest), its
  readable, writable and secret paths, a minimal `/dev` (`null`, `zero`,
  `full`, `random`, `urandom`, `tty`), a new `/proc`, a private `/tmp` and
  generated `/etc/passwd`, `/etc/group` and `/etc/hosts` (and the machine's
  resolver configuration with `(host-network)`), and the machine's musl
  loader at `/lib/ld-musl-x86_64.so.1` (the bootstrap's dynamically linked
  musl programs, BusyBox and OpenSSH, name it by that path rather than a
  store path); all read-only and `nosuid` but the writable paths and
  `/tmp`;
- its own cgroup under `/sys/fs/cgroup/services`, with its limits;
- a seccomp filter refusing system calls that change the kernel or the
  machine (modules, kexec, reboot, swap, clock, host name), mount file
  systems or create namespaces, inspect other processes (`ptrace`,
  `process_vm_*`), and large kernel interfaces services rarely need (BPF,
  perf events, keyrings, `userfaultfd`, `io_uring`), as well as 32-bit and
  x32 system calls; close to Docker's and systemd's defaults.

The service is PID 2: PID 1 of the container is a small process of
`steelman`'s that assembled the root, reaps orphans and exits with the
service's status, after which the kernel ends everything left in the
container. (A service as PID 1 would not receive the signals it has no
handler for, such as `steelman`'s SIGTERM.)

| Container option | |
|---|---|
| `(host-network)` | the machine's network (default: loopback only; reach the service through Unix sockets in a directory another service can read) |
| `(readable-paths "/run/app" ...)` | machine paths visible read-only (must exist; not inside `/dev`, `/proc`, `/tmp`, `/etc` or `/ruix`, nor inside each other) |
| `(memory-limit-mib 256)` | `memory.max` (needs memory cgroups: the server kernel, `linux-6.12.121-server`) |
| `(task-limit 64)` | `pids.max`: processes and threads |
| `(cpu-weight 100)` | `cpu.weight`, 1 to 10000 |
| `(allowed-system-calls "clock_adjtime" ...)` | calls the filter would refuse that this service needs (`unshare` also allows `clone` with namespace flags) |

A container with limits does not start where cgroups are unavailable
(`steelman` mounts cgroup v2 and enables the memory, pids and cpu
controllers for `/sys/fs/cgroup/services` at boot). Actions run in a
container of their own, outside the service's cgroup.

Version 2 systems get their network from their services: the initramfs
configures QEMU's user-network address only for version 1 manifests.

The ruix channel's service types:

| Service type | File | What |
|---|---|---|
| `dhcp-client-service-type` | `services/base.scm` | `(dhcp-client "eth0")`: a one-shot `networking` and the lease's service `dhcp-eth0`, both `ruix-net` (root, sandboxed, only `net_admin` once its sockets are open); DNS servers go to `/run/ruix/net/resolv.conf`, which `/etc/resolv.conf` links to |
| `static-networking-service-type` | `services/base.scm` | `(static-networking "eth0" "192.168.1.10/24" "192.168.1.1" (list "192.168.1.1"))`: a one-shot service |
| `ntp-service-type` | `services/base.scm` | ntpd-rs with NTS servers, as `ntp` (uid 123) with only `sys_time`; requires `networking` (below) |
| `syslog-service-type` | `services/base.scm` | `(syslog-configuration size-KiB keep)`: `steelman` writes `/dev/log`'s and the kernel's messages to `/var/log/messages`, rotated (below) |
| `openssh-service-type` | `services/openssh.scm` | post-quantum host key and key exchange by default |
| `cyhm-service-type` | `services/cyhm.scm` | can-you-hear-me's server, as its own account, with its token as a secret |
| `selah-service-type` | `services/selah.scm` | selah, the media server, in a container that reads the media libraries and writes only its own state; behind the reverse proxy (example: `scheme/systems/media.scm`) |
| `imago-service-type` | `services/imago.scm` | imago, the photo library, in a container without a network that reads libraries of photos and writes only its own state and what people upload; behind the reverse proxy (example: `scheme/systems/photos.scm`) |
| `surrealdb-service-type` | `services/surrealdb.scm` | SurrealDB on `127.0.0.1:8000`, in a container that writes only its database; its root password is a secret, and its caches follow its memory limit (example: `scheme/systems/database.scm`) |
| `acme-service-type` | `services/web.scm` | `ruix-acme`: certificates by DNS-01 through Cloudflare, in a container with the token secret (below) |
| `reverse-proxy-service-type` | `services/web.scm` | `ruix-proxy`: TLS 1.3 with post-quantum key exchange in front of the machine's web services, in a container (below) |
| `wasm-service-type` | `services/wasm.scm` | a WebAssembly component run by `ruix-wasm`, granted only what it declares, in a container (below) |

Every networking service type has a service named `networking`, so services
can `(requirement "networking")`. Add `userland` (`scheme/lib/userland.scm`)
to the system's definitions: it has the programs of these services and
`base-profile`.

### Networking

`dhcp-client-service-type`, `static-networking-service-type` and
`networking-service-type` (several interfaces; see [Routers](router.md))
write `/etc/ruix/network.conf` for `ruix-net` (`crates/net`), which sets
links, addresses and routes itself, over netlink. Each interface with DHCP
has a service of its own, `dhcp-<interface>`:

- it opens its sockets as root and then keeps only `CAP_NET_ADMIN`;
- the kernel drops the address if the lease ends without being renewed;
- after a restart it asks for the address it had, and an interface that
  comes back confirms its lease rather than losing it.

`ruix-net show` prints the links, addresses and routes; iproute2's `ip` and
`bridge` are in `base-profile`.

### Time

`ntp-service-type` runs ntpd-rs. Its default servers are asked over NTS (RFC
8915), which authenticates the time they give, so an attacker on the
network cannot shift the clock:

```scheme
(service ntp-service-type)
(service ntp-service-type
         (ntp-configuration (list "nts.example.org")
                            (plain-ntp-servers "192.168.1.1")))
```

`(plain-ntp-servers ...)` adds servers without NTS, whose answers can be
forged; keep them to your own network. With four or more servers, three
must agree before the clock changes. NTS uses TLS 1.3, and ntpd-rs asks for
the hybrid post-quantum key exchange (X25519MLKEM768) first; a server
without it gets X25519, and a recorded exchange broken later would reveal
only what the time was.

NTS checks certificates, which needs a roughly right clock. `steelman`
saves the time every ten minutes and at shutdown (`/var/lib/ruix/clock`)
while the clock is synchronised, and never starts a machine earlier than
that; a new image starts no earlier than when it was made. `ntp-ctl status`
needs `--config /etc/ntpd-rs/ntp.toml`.

### The system log

With `(service syslog-service-type)`, `steelman` keeps
`/var/log/messages`: what programs send to `/dev/log`, and the kernel's
messages, one line each, with the time, facility and priority:

```text
2026-12-22T18:30:53Z auth.info sshd[12]: Accepted publickey for root
```

The file is rotated at the configured size (1 MiB by default), keeping
`messages.1` (the newest) and so on. An unprivileged process reads and
checks the messages, never PID 1. What a service prints itself is in its own log,
`/var/log/ruix/<service>.log`.

### The reverse proxy and certificates

The web services run as two containers, so the program holding the DNS
token is not the one facing the Internet:

```scheme
(import "channel:ruix/scheme/lib/ruix-web.scm")      ; ruix-web-0.1.0, for (definitions ...)
(import "channel:ruix/scheme/lib/services/web.scm")

(service acme-service-type
         (acme-configuration "admin@example.org"
                             (list (acme-certificate "web" (list "example.org" "*.example.org")))))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "app.example.org" (unix-backend "/run/app" "http.sock"))
                (proxy-route "git.example.org" (tcp-backend "127.0.0.1:3000")))))
```

- **`acme-service-type`** runs `ruix-acme` as `acme` (uid 961) in a
  container with the machine's network. For each `acme-certificate` it
  keeps `/var/lib/acme/certificates/<name>/fullchain.pem` and `privkey.pem`
  (group `acme`, mode 0640), renewing 30 days before expiry (checked every
  12 hours; `(renew-days n)`). It answers DNS-01 challenges by adding
  `_acme-challenge` TXT records through Cloudflare's API, waits until
  `1.1.1.1` (`(acme-resolvers ...)`) sees them, and removes them
  afterwards. The token is the secret `/run/secrets/acme/cloudflare-token`
  (send it with `ruix deploy --secrets`); give it Zone:DNS:Edit and
  Zone:Zone:Read on the zone only. Let's Encrypt is the CA unless
  `(acme-ca url)`; try a configuration with `(acme-ca lets-encrypt-staging)`
  first.
- **`reverse-proxy-service-type`** runs `ruix-proxy` as `ruix-proxy` (uid
  960, in the `acme` group) in a container with the machine's network and
  only `net_bind_service`. It listens on port 443 (`(proxy-listen ...)`),
  redirects port 80 to HTTPS (`(proxy-redirect "none")` turns that off) and
  sends each host's requests to its backend: `(unix-backend dir socket)`,
  whose directory becomes visible to the proxy (a backend container needs
  no network at all), or `(tcp-backend "host:port")`. A route may be a
  wildcard, `*.example.org`.

TLS is 1.3 only, and key exchange must be post-quantum: X25519MLKEM768 or
SECP256R1MLKEM768, hybrids that stay secure if either half does. Current
browsers, curl with OpenSSL 3.5 and Go 1.24 or newer offer them; older
clients are refused unless `(classical-key-exchange)`. Certificates
themselves are ECDSA: no public CA issues post-quantum certificates yet.
The proxy serves HTTP/1.1 (no HTTP/2 yet) with upgrades (WebSocket)
passed through, answers 421 when a request's `Host` differs from its TLS
server name, sets `X-Forwarded-For`, `-Proto` and `-Host` itself
(discarding the client's), adds `Strict-Transport-Security` unless the
backend sets it, and rereads the certificate directory every 30 seconds.

### WebAssembly services

`wasm-service-type` runs a WebAssembly component (Phase 23) with
`ruix-wasm`, ruix's runner, which embeds Wasmtime. The component can use
only what its configuration grants, and the runner itself runs in a
container, so it is confined twice: by WASI's capabilities, and by the
container's namespaces, cgroup and system call filter.

```scheme
(import "channel:ruix/scheme/lib/ruix-wasm.scm")       ; ruix-wasm-0.1.0, for (definitions ...)
(import "channel:ruix/scheme/lib/services/wasm.scm")

(service wasm-service-type
         (wasm-service-configuration "hello" 980
           (file-append "hello-http-0.1.0" "/lib/wasm/hello_http.wasm")
           (wasm-environment (list (list "GREETING" "hi")))
           (wasm-directories (list "/var/lib/hello" "/data"))
           (wasm-read-only-directories (list "/srv/hello" "/static"))
           (wasm-secrets "token")))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "hello.example.org" (unix-backend "/run/hello" "http.sock")))))
```

The service runs as its own account (here `hello`, uid and gid 980). An
HTTP component (the `wasi:http/proxy` world) is served on
`/run/<name>/http.sock`, with a fresh instance for every request, and the
proxy reaches it there, so its container has no network at all. With
`(wasm-command "arg" ...)` a command component (`wasi:cli/command`) runs
once instead, as a one-shot service. Its exit status is passed on when
the component reports one (WASI's `exit-with-code`, which recent Rust
uses); otherwise any failure is status 1.

| Grant | |
|---|---|
| `(wasm-directories (list host guest) ...)` | writable; the host directory is created at activation, owned by the account |
| `(wasm-read-only-directories (list host guest) ...)` | read-only; must exist |
| `(wasm-secrets "file" ...)` | the secrets `/run/secrets/<name>/<file>` (owned by the account; send them with `ruix deploy --secrets`), visible read-only at `/secrets` |
| `(wasm-environment (list (list "NAME" "value") ...))` | environment variables |
| `(wasm-connect "ip:port" ...)`, `(wasm-listen "ip:port" ...)` | the only TCP addresses it may connect to or listen on; no UDP |
| `(wasm-name-lookup)` | DNS lookups |
| `(wasm-http-hosts "api.example.org" ...)` | the only hosts (or `host:port`) it may send HTTP requests to |

Any network grant gives the container the machine's network; without one
it has only loopback. Nothing else of the machine is visible: no other
files, no other addresses, no other hosts. Limits: `(wasm-memory-mib n)`
(each instance, 128 by default), `(wasm-timeout-seconds n)` (each
request, 30 by default; none for a command), `(wasm-container-memory-mib
n)` (the whole container, 512). An instance that exceeds a limit is
stopped and its request answered with 500; the next request gets a fresh
instance. Components are compiled by Cranelift when the service starts.

Components are packaged with `wasm-component-package` (see the guide for
agents): ruix builds them from source with its own WebAssembly toolchain,
`scheme/lib/wasm-toolchain.scm`.

## Secrets

`(secret "/run/secrets/cyhm/token" "cyhm" "cyhm" 256)` declares a file; the
manifest holds only its path, owner, group and mode (which may not give
other accounts access). Its contents never enter the store. `ruix deploy
<generation> --secrets <dir>` reads `<dir>/cyhm/token` and sends it over SSH
to `ruix secrets install`, which writes it into `/run/secrets`: a ramfs
mounted by `steelman` at boot (RAM only, never swapped), directories mode
0711. A reboot clears them; services needing them wait (`ruix ctl status`
says which secret is missing) until the next deploy.

## Generations

`ruix system build` records the commit of every channel the system was
built from in its provenance (`channel:<name>`, with `-dirty` for
uncommitted changes); `ruix system describe` shows them.

- `ruix system list-generations`: the retained generations, numbered in
  creation order, marking the current and booted ones.
- `ruix system roll-back`: switch to the generation before the current one.
- `ruix system delete-generations [<number>|<id>...]`: stop retaining them
  (all but the current and booted ones without arguments; those two are
  refused), remove their root views, and prune their Syslinux entries and
  kernels from the boot partition. `ruix gc` then collects what only they
  kept.
- `ruix system switch` and `ruix deploy` refuse a generation whose channel
  commit is not a descendant of the running system's (a downgrade), as
  Guix does, unless `--allow-downgrades`. The check needs the channel's
  Git repository (the channel set or `RUIX_CHANNEL_PATH`), so `deploy`
  makes it on the deploying machine (reading the target's
  `ruix system manifest`); a channel whose repository is not available is
  not checked, with a note.

## steelman

At boot `steelman` mounts a tmpfs `/run` and the ramfs `/run/secrets`,
mounts cgroup v2 at `/sys/fs/cgroup` (if the initramfs did not) with the
memory, pids and cpu controllers enabled for containers, sets the host
name, mounts the file systems and swap, writes the static files,
checks (`check-with`) and mounts the file systems, enables swap, runs
activation (also on every `reload`) and starts the services in dependency
order.

Services' output goes through a pipe to `steelman`, which writes
`/var/log/ruix/<service>.log` and rotates it at the system's
`service-log-rotation` size (`<service>.log.1` is the newest old log).

The control socket (`ruix ctl`, root only): `status`, `start`, `stop`,
`restart <service>`, `action <service> <action>`, `reload <manifest>`,
`poweroff`, `reboot`, `halt`, `suspend`. BusyBox's signals work too:
SIGTERM and Ctrl-Alt-Del reboot, SIGUSR2 powers off, SIGUSR1 halts.

Stopping the machine stops the services in reverse dependency order, then
every other process (SIGTERM, five seconds, SIGKILL), turns swap off,
unmounts the file systems (children first), remounts `/` read-only, syncs
and powers off, reboots or halts. `suspend` syncs and writes `mem` to
`/sys/power/state`.

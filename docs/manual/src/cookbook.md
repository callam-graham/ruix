# Cookbook

Short recipes for common homelab tasks. Each links to the chapter with the
details.

## Keep your machines in a channel

Put your packages and machines in a Git repository of your own, signed
like the ruix channel (see [Channels](channels.md)):

```text
my-homelab/
  .ruix-authorizations          # the keys allowed to sign commits
  scheme/lib/my-services.scm    # service types and package definitions
  scheme/systems/server.scm     # (operating-system ...)
```

Build a machine from it with `ruix system build --channel my-homelab
scheme/systems/server.scm`, or from a checkout with
`RUIX_CHANNEL_PATH=ruix=<ruix checkout>:my-homelab=<checkout>`.

## Deploy a change to a running machine

```sh
gen=$(ruix system build scheme/systems/server.scm --store ~/ruix-store | tail -n1)
ruix deploy "$gen" --target root@server --secret-key ~/.config/ruix/deploy.key \
  --store ~/ruix-store --secrets ~/homelab-secrets
```

`deploy` sends only the store paths the machine lacks (signed with your
deployment key, which the machine's `(authorized-keys ...)` lists), the
system's secrets into its RAM-only `/run/secrets`, and switches: changed
services restart; if one fails to start, the machine stays on the
previous generation. It refuses a generation built from older channel
commits than the running one (`--allow-downgrades` to override). Make a
deployment key with `ruix substitute-key generate deploy-1 --secret-out
~/.config/ruix/deploy.key`.

## Roll back

On the machine:

```sh
ruix system list-generations
ruix system roll-back
```

or choose an older generation in the boot menu. Generations stay until
you delete them: `ruix system delete-generations 3 4`, then `ruix gc`.

## Add a service

Write a service type (see [Operating systems and services](systems.md))
or use one of ruix's (`dhcp-client-service-type`, `ntp-service-type`,
`syslog-service-type`, `openssh-service-type`, ...), and add it to the
system's `services`. A minimal service of your own, with its own account
(`restic-0.18.0` stands for a package you have written):

```scheme
(simple-service "backup" steelman-root-service-type
  (list (steelman-service "backup"
          (list (file-append "restic-0.18.0" "/bin/restic") "backup" "/var/lib/data")
          (user "backup") (writable-paths "/var/cache/backup"))))
```

with `(user-group "backup" 970)` and `(user-account "backup" 970 "backup"
"/var/cache/backup")` contributed to `account-service-type`, and a
`create-directory` activation for its directory.

## Serve a web application behind the proxy

Run the application in a container listening on a Unix socket, and route
a host name to it; certificates come from Let's Encrypt by DNS-01 through
Cloudflare (send the token with `ruix deploy --secrets`):

```scheme
(service acme-service-type
         (acme-configuration "admin@example.org"
                             (list (acme-certificate "web" (list "example.org" "*.example.org")))))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "app.example.org" (unix-backend "/run/app" "http.sock")))))
```

The application's service has `(writable-paths "/run/app")` and
`(container)`: with no network it is reachable only through the proxy.
`scheme/systems/web.scm` is a complete machine.

## Run a WebAssembly service

Package the component with `wasm-component-package`, then declare it with
its grants and route to it:

```scheme
(service wasm-service-type
         (wasm-service-configuration "hello" 980
           (file-append "hello-http-0.1.0" "/lib/wasm/hello_http.wasm")
           (wasm-directories (list "/var/lib/hello" "/data"))))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "hello.example.org" (unix-backend "/run/hello" "http.sock")))))
```

[Service isolation](isolation.md) explains what the component can reach,
how to write one, and how to find out why something is refused.

## Give a service a secret

Declare it, with the service's account as owner:

```scheme
(simple-service "backup-secret" secret-service-type
  (list (secret "/run/secrets/backup/password" "backup" "backup" 256)))
```

add `(secrets "/run/secrets/backup/password")` to the service, keep the
file at `~/homelab-secrets/backup/password`, and deploy with `--secrets
~/homelab-secrets`. After a reboot, deploy again (with the same
generation) to restore it.

## Add a disk

```scheme
(file-systems
 (list (file-system "/" "LABEL=RUIXROOT" "ext4")
       (file-system "/data" "LABEL=data" "ext4" (create-mount-point)
                    (check-with (file-append "e2fsprogs-1.47.4" "/sbin/e2fsck")))))
```

Format it once with `mke2fs -L data`. `steelman` checks and mounts it at
boot, and unmounts it at shutdown.

## Check for vulnerabilities

```sh
ruix lint --cve scheme/chains/r2-system.scm               # the system packages
ruix system describe <generation> --cve                  # a deployed generation
```

The ruix repository runs this weekly (`cve.yml`). A fix comes as a
rebuilt package, or as a graft: `(replacement "<old>" "<new>")` in a
channel makes every system built from it use the new package without
rebuilding the others (see [Security updates](security.md)).

## Package something

See [Writing packages](packages.md). In short: download the source, hash
it, write a `gnu-package`, and `ruix build` it.

## Make a container image

```sh
ruix pack scheme/packages/hello.scm --format oci --output hello.tar \
  --entry-point bin/hello --tag hello:2.12.2
podman load < hello.tar
```

## Reproduce a build

```sh
ruix build scheme/packages/hello.scm --check        # rebuild and compare
ruix challenge scheme/packages/hello.scm             # compare with the substitute servers
```

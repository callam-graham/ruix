# Building apps for ruix

This chapter is for people and agents writing applications meant to run on
ruix: services you write yourself, rather than software you package. An
app's repository should link here from its `AGENTS.md` and say how the app
maps onto it (which service type, which grants, which parts are
WebAssembly).

The conventions below make an app easy to package, confine and deploy on
ruix. None of them ties the app to ruix: a program that follows them runs
just as well under systemd, in Docker or by hand.

## Choosing the language

**Apps for ruix are Rust-first.** Write every part of an app in Rust unless
this section allows otherwise:

| Part | Use |
|---|---|
| Services, command-line tools, desktop programs | Rust |
| Web app backends | Rust: not Node, Python, PHP or similar |
| Web interfaces | served by the Rust backend; HTML and plain files, or Rust compiled to WebAssembly (see [Builds](#builds)) |
| Databases | favour ones written in Rust; SurrealDB is the main one (see [Database](#database)) |
| Android apps | Rust where possible, Kotlin where Android needs it |

Prefer Rust for dependencies and for the services an app relies on, too,
even when the Rust project is younger than its C counterpart. Where nothing
in Rust does the job (ffmpeg, for example), use what does, and record in
the app's documentation what it is and why.

**Android is the one exception to writing the app itself in Rust.** Kotlin
is acceptable where the app has to interface with the Android operating
system: activities and other user interface, services, notifications,
permissions, media sessions and other platform APIs. Keep that layer thin.
Protocol, networking, storage, cryptography and the app's own logic belong
in Rust crates, shared with the server where they can be and called from
Kotlin through bindings (UniFFI, for example).

## Choosing how the app runs

ruix runs a service in one of three ways (see [Service
isolation](isolation.md)):

| | Use it for |
|---|---|
| **WebAssembly component** (`wasm-service-type`) | request handlers, APIs and plugins that fit WASI 0.2: the strongest confinement and the fewest moving parts |
| **Native container** (`(container ...)`) | everything that does not fit WebAssembly yet: its own closure, namespaces, limits and system call filter |
| **Sandboxed service** (the default) | system services that need the machine itself (networking, time) |

**ruix favours WebAssembly where it is a good fit, but does not force it.**
Choose a component when the app (or a part of it) fits; otherwise write an
ordinary native program and run it in a container. A container is still
strongly confined, and an app can move to WebAssembly later, as WASI grows.

A component fits when the work is:

- written in Rust (or another language with mature `wasm32-wasip2`
  support);
- request and response: each request is handled by a fresh instance, so
  state lives in a granted directory or another service, not in memory;
- single-threaded within a request (no threads in WASI 0.2);
- free of devices, GPUs, `mmap`, child processes and C libraries that
  assume them (ffmpeg, most ML runtimes);
- plain HTTP: no WebSocket or other long-lived server connections, no UDP,
  no listening on Unix sockets from inside the component (the runner
  serves HTTP for it).

Run it natively in a container when it needs any of those, or when
performance matters more than the extra wall (a component runs somewhat
slower than native code).

Many apps split well: a native core for heavy work (transcoding, indexing,
inference, a database) and WebAssembly components at the edges (the HTTP
API, plugins, user-supplied extensions). An agent harness running its
tools as components, each granted only what it needs, is a strong fit.

## The contract

Whichever way it runs, an app should behave like this.

### Process

- Stay in the foreground: no daemonising, no PID files. `steelman`
  supervises it and restarts it if it fails.
- Exit cleanly on SIGTERM within a few seconds (ten by default before
  SIGKILL).
- Fail fast: if configuration or a secret is missing, print what is
  missing and exit non-zero. Start quickly; do one-time work (database
  migrations, for example) at start-up, idempotently, or as a service
  action (`ruix ctl action <service> <name>`).
- Run as an unprivileged account with no capabilities. Do not need root,
  setuid helpers or writes to `/etc`.
- Threads and processes count against the container's task limit; say in
  the app's documentation how many it needs.

### Configuration

- Take configuration from command-line arguments and environment
  variables. A configuration file is fine if the path is an argument: ruix
  generates it into the store or `/etc`, read-only.
- The app must not need to write its own configuration, and must not need
  an interactive setup step to start. Settings changed at run time belong
  in the data directory.

### State

- Keep all persistent state in one data directory given as an argument
  (for example `--data /var/lib/media`). It is the only writable path; the
  rest of the file system is read-only.
- `/tmp` is private and cleared when the service restarts.
- Large libraries (media, photos) are separate directories, given as
  arguments, so they can be granted read-only where the app only reads
  them.

### Secrets

- Read secrets from files, with the path as an argument
  (`--token-file /run/secrets/media/token`); a component sees them under
  `/secrets`. Never from the configuration (the store is world-readable)
  and preferably not from environment variables.
- Secrets live in RAM (`/run/secrets`) and arrive with `ruix deploy
  --secrets`; the service starts once they exist.

### Network

- Serve HTTP on a Unix socket whose path is an argument (`--listen
  unix:/run/media/http.sock`), and also on TCP for use outside ruix. On
  ruix, the backend's container then has no network at all.
- Leave TLS to `ruix-proxy`, which terminates TLS 1.3 with post-quantum key
  exchange and obtains certificates through `ruix-acme`. Serve plain HTTP
  behind it.
- Trust `X-Forwarded-For`, `X-Forwarded-Proto` and `X-Forwarded-Host` from
  the proxy (it sets them and discards the client's). Use them for links
  and logging rather than the socket's address.
- The proxy speaks HTTP/1.1 to backends and passes upgrades (WebSocket)
  through, so native apps may use WebSockets; components cannot serve
  them yet.
- Outgoing connections must be declarable: list the hosts or addresses the
  app contacts. A component is granted exactly those; a native container
  gets the machine's network (`(host-network)`) if it needs any.
- Do not require a fixed port or host name; take them as arguments.

### Database

SurrealDB is the main database for apps on ruix. For data only one app
uses, embed it as a library (the `surrealdb` crate with SurrealKV) in the
app's data directory; SQLite is acceptable where SurrealDB does not fit.
When apps share data, or people query it, use the database service:

```scheme
(service surrealdb-service-type
         (surrealdb-configuration (surrealdb-memory-mib 2048)))
```

- It listens on `127.0.0.1:8000`, so the app's container needs
  `(host-network)`. Take the address as an argument.
- Its root password is the secret `surrealdb/root`. An app never uses it:
  an administrator gives each app a user of its own database, once:

  ```console
  # SURREAL_PASS=$(cat /run/secrets/surrealdb/root) \
      /sbin/surreal sql --endpoint ws://127.0.0.1:8000 --username root
  > DEFINE NAMESPACE app; USE NS app; DEFINE DATABASE app; USE NS app DB app;
  > DEFINE USER app ON DATABASE PASSWORD "..." ROLES EDITOR;
  ```

  (`--password` would show the password in the process list. Upstream's
  `surreal sql` also saves what is typed to `history.txt`; `/sbin/surreal`
  prevents that.)
- The app reads that password from a secret of its own
  (`/run/secrets/<app>/db`), signs in at the database level, and keeps
  trying if the database is not up yet or its user does not exist.
- Guests are refused, and queries cannot make outgoing connections unless
  the system allows it (`surrealdb-arguments`).

The options are in `scheme/lib/services/surrealdb.scm`; an example system
is `scheme/systems/database.scm`.

### Logging

- Write logs to standard output and standard error, one line per event.
  `steelman` writes them to `/var/log/ruix/<service>.log` and rotates them.
  Do not write log files of your own.

### Cryptography

- ruix requires post-quantum asymmetric cryptography, as hybrids during the
  transition. Where the app does TLS itself (outgoing requests, a client),
  use rustls with aws-lc-rs and prefer X25519MLKEM768. Where it signs or
  encrypts, choose a hybrid (ML-DSA with Ed25519, ML-KEM with X25519) or
  record why not.

### Experimental native connections

The workspace crate `ruix-connect` provides a client stream interface and
an in-memory registry of per-installation grants. Enrollment is offline.
The registry permits one pending or active stream per grant, up to 32 in
total. Await revocation from an administrative task to drain the handler.
Rotate to a new ID and secret with a higher generation. A restored policy
requires an independently current authority. The test registry is ephemeral.
Each connection attempt gets a fresh session ID. The isolated test peer
remembers accepted IDs across restarts of the same database. A second
application or device uses a separate grant. The test database still
shares a failure domain with its host. Keep deployed services on their
existing connections.
Run `cargo test -p ruix-connect` to exercise the lifecycle. On Linux with
OpenSSL supporting X25519MLKEM768, add `--features private-tls` to exercise
a certificate-free TLS 1.3 handshake with a unique offline key per installation
and service. This experiment connects two in-memory endpoints only. TLS may
reply before authentication. No public listener is provided. The separate
Verus model checks revocation policy under idealized atomic grant changes.
It does not verify the runtime or transport.
A separate test authenticates the first TLS record before starting server TLS.
Verus checks its executable counter decision. The separate Linux test
`python3 docs/application-transport/lab/udp.py` measures UDP and ICMP replies
on isolated loopback. It requires unprivileged user and network namespaces.

### Builds

- Commit `Cargo.lock`, and build with `--locked`. ruix pins every crate
  from it (`ruix import crates`) and checks it against known
  vulnerabilities (`ruix lint --cve --cargo-lock Cargo.lock`): keep that
  clean.
- Nothing may download during the build: no `build.rs` fetching, no
  downloaded models or assets. Vendor them or make them run-time data.
- Tests run in the build, in a sandbox with no network and no home
  directory: tests that need either are skipped or marked `#[ignore]`.
- Builds must be reproducible: no timestamps, host names or random values
  in the output.
- Prefer pure-Rust dependencies. `cargo-package` builds statically against
  musl; C libraries make packaging harder (see the limits below).
- ruix does not package Node, so a web interface must be buildable without
  npm (plain files, or a Rust/WebAssembly front end), or shipped as
  prebuilt files in the release.

## Packaging and deploying

The package recipe lives in the channel that deploys the app, not in the
app's own repository (a recipe cannot pin the commit it is in). Public
apps are packaged in the ruix channel, as Guix packages upstream software;
private apps in a private channel. The recipe pins a tagged release:

```console
$ ruix import crates Cargo.lock --name media-crates > scheme/lib/media-crates.scm
$ ruix lint --cve --cargo-lock Cargo.lock
```

```scheme
;; A native program (static, musl):
(define media
  (cargo-package "media-0.3.0" "media-0.3.0.tar.gz" "<sha256>"
                 (list "https://github.com/<owner>/media/archive/refs/tags/v0.3.0.tar.gz")
                 media-crates
                 (cargo-packages "media-server")))

;; A WebAssembly component:
(define media-api
  (wasm-component-package "media-api-0.3.0" "media-0.3.0.tar.gz" "<sha256>"
                          (list "<url>") media-crates))
```

Components deploy with `wasm-service-type` (see [Service
isolation](isolation.md)). A native app gets a service type of its own,
written once in the channel, so a system only states its choices:

```scheme
(define (media-configuration library) (list "media" library))

(define media-service-type
  (service-type
   "media"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "media"
                (list (file-append "media-0.3.0" "/bin/media-server")
                      "--listen" "unix:/run/media/http.sock"
                      "--data" "/var/lib/media"
                      "--library" (cadr c)
                      "--token-file" "/run/secrets/media/token")
                (user "media")
                (writable-paths "/run/media" "/var/lib/media")
                (secrets "/run/secrets/media/token")
                (container (readable-paths (cadr c))
                           (memory-limit-mib 2048)
                           (task-limit 256))))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "media" 990)
                        (user-account "media" 990 "media" "/var/empty"))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory "/run/media" 493 (owner "media") (group "media"))
                        (create-directory "/var/lib/media" 448 (owner "media") (group "media")))))
    (service-extension secret-service-type
      (lambda (c) (list (secret "/run/secrets/media/token" "media" "media" 256)))))
   (%refuse-extensions "media")
   (%refuse-extensions "media")
   (list)))
```

The system then routes a host name to it:

```scheme
(service media-service-type (media-configuration "/srv/media"))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "media.example.org" (unix-backend "/run/media" "http.sock")))))
```

Clients (Android, desktop) are built and shipped outside ruix, which is a
server distribution; keep them in the app's repository next to the
protocol crate they share with the server. Android clients follow [the
language rules above](#choosing-the-language).

## What ruix does not provide yet

Plan around these, and record what your app needs (below):

- Containers cannot share a private network yet: a client reaches a TCP
  service in another container (SurrealDB, for example) only through the
  machine's network.
- No device access in containers: their `/dev` is minimal, so no GPU or
  hardware video acceleration.
- `cargo-package` builds static musl programs; Rust programs linking C
  libraries through glibc (ffmpeg, libvips) need a build system extension.
- HTTP/1.1 only between proxy and backends; no HTTP/2 or HTTP/3 to
  clients yet.
- WASI 0.2 only (no threads, no WebSocket serving); WASI 0.3 is not yet
  supported.
- x86_64 only.

## Telling ruix what an app needs

When an app needs something ruix lacks, add it to "What the apps need" in
the roadmap (`docs/roadmap-after-phase7.md`), naming the app and why. Work
on ruix reads that list when it plans a phase, so apps' needs become
features deliberately rather than as workarounds in an app.

## Checklist for agents

Before proposing an app's design or a change to it:

1. Rust for every part, including web backends; a database written in Rust
   (SurrealDB first). Kotlin only in an Android app, only where it meets
   the operating system.
2. Decide per part: WebAssembly component if it fits (above), else a native
   container. Say which and why.
3. Configuration by arguments and environment; state in one data
   directory; secrets from files; logs to standard output.
4. HTTP on a Unix socket (and TCP), plain, behind the proxy; outgoing
   connections listed.
5. `Cargo.lock` committed; no network in the build or the tests;
   `ruix lint --cve --cargo-lock` clean; no Node.
6. Post-quantum (hybrid) for any asymmetric cryptography the app does.
7. Anything ruix lacks goes into the roadmap's "What the apps need", not
   into a workaround.

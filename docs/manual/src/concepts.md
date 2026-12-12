# Concepts

## The store

The store holds every package output, source and system generation as an
immutable directory or file named `/ruix/store/<hash>-<name>-<output>`.
Its metadata (outputs, their content hashes and references, seeds, roots)
is in `metadata.sqlite` beside it. Store objects are read-only, and nothing
in the store is ever changed in place: a new version is a new path.

- **References.** When a build finishes, ruix scans its output for the
  store paths it mentions; those are its run-time references. An output's
  *closure* (`ruix closure`) is everything it refers to, transitively:
  exactly what a machine needs to run it.
- **Garbage collection.** `ruix gc` deletes whatever no *root* keeps alive.
  Roots are system generations, profile generations and named roots
  (`ruix root add`).
- **Verification.** `ruix store verify` rechecks every object against its
  recorded hash; `--repair` replaces damaged ones from substitutes.
- **Your store or the daemon's.** A store can be any directory you own
  (`--store ~/ruix-store`, default `.ruix`). On a ruix machine, `ruix
  daemon` serves the shared store `/ruix` to every user, as its own
  unprivileged account.

## Recipes, derivations and seeds

A **recipe** is Steel code that declares packages. Evaluating it produces
**derivations**: a build's complete description (its builder, arguments,
environment, inputs and outputs). A derivation's ID is the hash of that
description, and its output paths follow from the ID, so they are known
before anything is built and change whenever anything that went into the
build changes.

The leaves of the graph are **seeds**: source archives pinned by SHA-256
(`(source "hello-2.12.2.tar.gz" "<sha256>" (list "<url>" ...) "source")`).
ruix downloads them itself, checks the hash, and passes them into the build
read-only. Builds never have network access.

**Builds** run in a Bubblewrap sandbox: a private file system holding only
the declared inputs and what they refer to at run time (their closures),
no network, a fixed environment, and supervision (logs under `ruix log`, a
watchdog for silent or overlong builds). Package builds also get a minimal
`/etc/passwd`, `/etc/group` and `/etc/hosts` (the build user and
`localhost`), as Guix's do, for test suites that need them. Most
packages are built by GCC 13.4.0 and link dynamically against glibc 2.44,
as Guix's do: each binary names its libraries' store paths (RUNPATH), and
the build checks that every library it needs is among its declared
inputs. The bootstrap itself is static against musl, and ruix's own
programs are static Rust. `ruix linkage` reports how any output is linked.

The `ruix` repository's `scheme/` holds the recipes: `lib/` (libraries),
`chains/` (the bootstrap, stage by stage), `packages/` (individual
packages) and `systems/` (example machines).

## The bootstrap

Everything in ruix is built from source, starting at the stage0 hex0 seed
(a few hundred bytes of hand-checked machine code): through Mes, TinyCC
and early GCCs (following live-bootstrap), to GCC 13.4.0 and the system
packages (R2.12), Perl and Python (R3), Rust through mrustc (R4), ruix
itself and Bubblewrap (R5), and the image tools (R6). The chain is
reproducible bit for bit, which CI checks regularly; its outputs are
published as signed substitutes.

## Substitutes

A **substitute** is a prebuilt output: an archive and a signed *info*
document stating its store path, content hash and references. ruix uses
one only if a trusted key signed it and the unpacked content matches the
hash, so a substitute server can withhold outputs but not forge them.
Signing keys are hybrid ML-DSA-65 + Ed25519. `ruix publish` writes
substitutes; `ruix challenge` compares your builds with a server's.

## Generations

A **generation** is one built configuration: a system generation (a
machine's whole configuration: packages, accounts, `/etc` files,
services, kernel) or a profile generation (a user's set of packages).
Generations are store objects, kept as GC roots; switching between them is
atomic, and old ones remain until you delete them.

On a machine, each system generation has a boot entry, so you can also go
back from the boot menu. `ruix system switch` applies a generation live,
restarting only the services that changed and undoing the switch if one
fails to start.

## Operating systems and services

A machine is declared as an `operating-system` (after Guix): host name,
kernel, file systems, accounts, and **services**. A service type says what
it contributes to the system (a supervised process, accounts, `/etc` files,
directories, secrets) and can be extended by other services; the whole is
folded into the generation's manifest. `steelman`, ruix's PID 1, runs each
service as its own account in a sandbox; a service may instead be a
**container** (its own namespaces, a root holding only its store closure,
cgroup limits, a system call filter), and a **WebAssembly component** runs
in a container with only the files, addresses and hosts it is granted. See
[Operating systems and services](systems.md) and
[Service isolation](isolation.md).

## Secrets

A secret (an API token, say) is declared by path, owner and mode only; its
contents never enter the store or the manifest. `ruix deploy --secrets`
sends them over SSH into `/run/secrets`, which lives in RAM only.

## Channels

A **channel** is a Git repository of recipes whose commits must be signed
by authorised keys (listed in the repository itself, starting from a
pinned *introduction* commit). `ruix pull` fetches and authenticates
channels; recipes import other channels' libraries as
`channel:<name>/<path>`. The ruix repository is the `ruix` channel; your
own packages and machines belong in a channel of your own. See
[Channels](channels.md).

## Grafts

A **graft** delivers a fix without rebuilding everything that depends on
it: `(replacement "openssl-3.5.10" "openssl-3.5.11")` makes every output
that refers to the old package at run time refer to the new one instead,
by rewriting the references (paths have equal lengths). A graft reaches
whatever is loaded at run time: shared libraries of dynamically linked
packages, configuration, scripts, profiles and data. Code compiled into a
statically linked binary (the bootstrap, ruix's own programs) needs a
rebuild. See [Security updates](security.md).

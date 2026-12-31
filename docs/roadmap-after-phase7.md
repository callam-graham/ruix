# Roadmap after Phase 7

Status: **approved 2026-12-08**, including the phase order (written
2026-12-03 while Phase 7 builds ran). Phases 8–12 are adopted into
[the plan](../plan.md) §6 with the gates below; this file keeps the detail.

## Where ruix stands against Guix

When Phase 7 is complete, ruix has Guix's core model: recipes evaluated into
derivations, an isolated input-addressed store, system generations with
reboot rollback, service composition with a Rust PID 1, and a source
bootstrap from a small seed (hex0 to GCC, then Rust from mrustc). What it
lacks is most of Guix's day-to-day use:

| Guix feature | ruix after Phase 7 |
|---|---|
| Substitutes (signed binary downloads) | none: every machine builds everything |
| Channels, `guix pull`, `describe`, `time-machine` | the repository checkout is the only source of recipes |
| Per-user profiles (`install`, `remove`, `upgrade`, roll back) | system generations only |
| `guix shell` (ad hoc and container environments) | none |
| `guix pack` (tarballs, Docker/OCI images) | none |
| `guix home` | none |
| Live `system reconfigure` | new generations need a reboot |
| `guix deploy`, installer | none |
| Grafts (fast security updates) | none: a fix rebuilds every dependent |
| Breadth: thousands of packages, importers, `refresh`, `lint`, CVE checks | about 100 bootstrap and system packages |
| The Guix manual | developer documents only |

## Proposed phases

The order follows dependency and value. Substitutes come first, because every
later phase is impractical if each machine must rebuild the toolchain (R2
alone is about four hours on GitHub's runners).

### Phase 8: Signed substitutes

**Scope:** Let a machine download an output built elsewhere instead of
building it, trusting only outputs signed by a key it has authorised.

**Deliverables:**
- A deterministic archive of a store output (sorted entries, modes,
  symlinks; no timestamps or owners), compressed with zstd and split into
  parts below a size limit (GitHub release assets must be under 2 GiB).
- A signed info document per output: store path, derivation key, content
  hash (the `outputs.hash` the store already records), references, archive
  parts with their hashes and sizes, and an Ed25519 signature over all of it.
- `ruix publish` (write archives and info documents for a set of roots) and
  substitution in `ruix build`: before building a derivation, look its
  output up on the configured substitute URLs; accept it only if the info
  document is signed by an authorised key, every archive hash matches, and
  the unpacked output has the signed content hash; otherwise build.
- Host-independent URL layout, so a server is just a base URL:
  `<base>/info/<path-hash>` and `<base>/archive/<archive-hash>`. Several
  URLs are tried in order (for example a homelab mirror, then GitHub).
- `chain.yml` publishes the outputs of each successful stage, signing in CI.

**Progress (branch `substitutes`, 2026-12-04):** the `ruix-substitute`
crate (archive = the store's canonical `ruix-tree-v1` stream, so an
archive's SHA-256 is the content hash; signed info documents; named
Ed25519 keys; zstd parts of at most 1 GiB; verified restore);
`ruix build --substitute-urls "<url> ..." --trusted-keys <file>` tries
substitutes before realising a derivation's inputs, substitutes runtime
references first, fetches sources only for derivations it builds, and
falls back to building on any failure; `ruix publish` and
`ruix substitute-key generate`. A fresh store built the stage0 chain
entirely from substitutes published from the development store. On main,
`chain.yml` publishes each stage to the release `substitutes-<stage>`,
signed by `ruix-github-1` (`keys/substitutes.pub`; the secret is only in
the RUIX_SUBSTITUTE_KEY Actions secret). First result (2026-12-04): a
fresh, empty store on the development host built `r2-system.scm` from
the `substitutes-r2-system` release in 4 min 25 s (`built 0, substituted
25, reused 3`; about 245 MiB downloaded), and all 40 outputs it holds
are identical to the R2.12 reproducibility record.

**Gate passed (2026-12-09):** `bootstrap/test-substitute-trust.sh`
(record `docs/phase8-records/substitute-trust.txt`). A fresh store
substitutes the R2.12 system entry from the releases over HTTPS with
nothing built. From a local mirror of `core-profile`'s published
substitute, a tampered archive part, an altered info document, an
unsigned one, one signed by an untrusted key (named like the real key)
and one validly signed by a trusted key but claiming the wrong content
hash are each refused, and ruix builds `core-profile` locally to the
published content hash; the unmodified mirror is accepted. Without
substitutes, a local rebuild of zlib, OpenSSH and `core-profile` (and,
since the substituted store lacks them, 44 earlier chain steps from the
stage0 seed) gives 98 outputs, all identical to the release or the R2.12
reproducibility record. Remaining conveniences: a substitute configuration
file (added with Phase 9: `<config>/substitutes`, see `docs/channels.md`); the releases lack
the chain's earliest outputs (stage0-posix, Mes), which the first chain
store never held; and `ruix build` realises every missing intermediate
derivation of a plan, even when the outputs that need it are present.

**Gate:** a fresh machine builds the R2.12 system with every output
substituted (no local builds); a tampered archive, an unsigned or
wrongly-signed info document, and a content-hash mismatch are each refused
and fall back to building; a sample of substituted outputs is rebuilt
locally and matches (`RUIX_REFERENCE_OUTPUTS`).

**Decisions for the user:** where substitutes are hosted (see below) and
where the signing key lives.

### Phase 9: Channels and updates

**Scope:** Recipes come from versioned, authenticated channels rather than
the checkout.

**Deliverables:** a channel is a Git repository of Steel recipes; `ruix pull`
fetches the configured channels, authenticates the new commits (signed by
keys the channel authorises, following Guix's channel authentication), and
records them in a lock file; `ruix describe` prints the channel commits in
use; `ruix time-machine` evaluates with older commits. Substitutes are
looked up by the same derivation keys, so a pulled channel finds the
outputs CI built for that commit.

**Gate:** two machines on the same channel commits evaluate identical
derivations; an unauthorised commit is refused; a pull followed by a
rollback restores the earlier recipes.

Gate passed 2026-12-09 (`docs/phase9-records/channel-gate.txt`; design
in `docs/channels.md`).

### Phase 10: User profiles and environments

**Scope:** Package management for users, not only systems.

**Deliverables:** per-user profiles with generations (`ruix install`,
`remove`, `upgrade`, `list-generations`, `roll-back`); `ruix shell` for
ad hoc environments, with `--container` using the existing sandbox;
`ruix pack` producing relocatable tarballs and OCI images; later,
`ruix home` for declarative per-user configuration.

**Gate:** a user installs, upgrades and rolls back packages without root;
`ruix shell --container` runs a command that sees only the requested
packages; a packed OCI image runs under a standard container runtime.

Gate passed 2026-12-09 (`docs/phase10-records/profiles-gate.txt`; design
in `docs/profiles.md`). `ruix home` and relocatable packs remain.

### Phase 11: Live system operations

**Scope:** Change running systems safely.

**Deliverables:** `ruix system reconfigure` switching to a new generation
without a reboot (activation plus supervisor service replacement, with
reboot still available for kernel changes); `ruix deploy` for remote
machines over SSH (copy closures, substituting where possible, then
activate); an installer image; a **shared store** for every user of a
ruix system (added 2026-12-09).

The shared store follows Guix's daemon model. A root-owned build daemon
owns `/ruix/store`, and users ask it for builds and substitutes over a
Unix socket. It accepts only outputs it built itself from a derivation,
in the existing sandbox under dedicated build accounts, or substitutes
signed by keys that root trusts, so one user cannot place an output
another user will run. Per-user profiles and their GC roots live under
`/ruix/var/profiles/per-user/<user>`, registered with the daemon. Phase
10's profile code is reused; commands reach the store through the daemon
when it runs. Phase 10's per-user store remains the rootless mode for
hosts without the daemon (as Nix's portable mode).

**Gate:** a service configuration change is applied live in the QEMU
system, a failed activation leaves the old generation running, and a
remote QEMU machine is deployed over SSH. In the QEMU system, two
unprivileged users install through the daemon. An output both need is
stored once. A user cannot add an unsigned, untrusted or mismatched
substitute, or write to the store directly. `ruix gc` keeps every user's
profile generations.

Gate passed 2026-12-09 (`docs/phase11-records/`; design in
`docs/live-systems.md`). Separate build accounts and an interactive
installer remain.

### Phase 12: Security updates and breadth

**Scope:** Keep systems patched and grow the package set.

**Deliverables:** grafts (substitute a fixed dependency into existing
outputs by rewriting references, without rebuilding dependents);
importers (crates.io first, then others) and an updater (`ruix refresh`);
`ruix lint`; a CVE check against package versions; the packages a homelab
server needs (web server, databases, container runtime, monitoring); a
second architecture (aarch64) once the bootstrap allows.

**Gate:** a grafted fix reaches a system without rebuilding dependents and
the graft is visible in `ruix describe`; a set of homelab services runs from
ruix packages.

Gate passed 2026-12-09 for the first homelab service, can-you-hear-me
(`docs/phase12-records/homelab-gate.log`, `docs/security-updates.md`); the
graft is shown by `ruix system describe`. More services, non-crate CVE
data and aarch64 remain.

### Phase 13: Comparison with Guix (final phase, added 2026-12-09)

**Scope:** An evidence-based comparison of ruix with current Guix. The
aim is to find what ruix lacks, where its design differs and where it
falls short, not to make ruix a Rust copy of Guix.

**Deliverables:**

- **The Guix sources.** Fetch the latest Guix source (the newest release
  tag, plus `master` at a recorded commit, with its hash) and the
  matching manual. The pinned manual in `docs/reference/guix/` is
  updated or compared against it.
- **`docs/guix-comparison.md`.** For each area it records how Guix does it
  (citing Guix source files at the pinned commit), how ruix does it (code
  and docs), and a status: present, partial, different by design, or
  missing. The areas:
  - the store and daemon;
  - derivations and build isolation;
  - the bootstrap and trust root;
  - package definitions, build systems and package coverage;
  - grafts;
  - substitutes (`challenge`, `weather`);
  - channels and authentication;
  - profiles, `home`, `shell`, `pack` and containers;
  - `operating-system` (bootloaders, file systems, users, networking,
    services and Shepherd versus `ruix-init`);
  - `system reconfigure`, `deploy` and installers;
  - system tests;
  - GC and store tooling (`size`, `graph`, `gc` options, `describe`);
  - importers, updaters, `lint` and CVE checks;
  - architectures and cross-building;
  - documentation.
- **A ranked shortfall list:** security and correctness first, then gaps
  in features users rely on, then conveniences. Each entry gets an
  effort estimate, the place where ruix's different choices (Steel and
  IR, Rust PID 1, per-step bootstrap) help or hurt, and proposed
  follow-up work.

**Gate:** the report pins the Guix commit and archive hash it read. Every
area has a status with references on both sides. The ranked shortfalls
and follow-up proposals are reviewed with the maintainer before any of
them is scheduled.

Gate passed 2026-12-10. The report is `docs/guix-comparison.md`, pinned
to Guix master `173a766c`. The maintainer reviewed the ranked shortfalls,
and the review produced Phases 14–17 below and
`docs/design-decisions.md`.

## Phases after the Guix comparison (approved 2026-12-10)

Priorities from the review:
- **Security first.**
- **An installed ruix system is the primary target**: the shared store run by the daemon. Per-user stores on other distributions keep working, as a secondary mode.
- **x86_64 only.** ARM may come later, at low priority.
- **User documentation waits** until the project is more established.
- **Post-quantum cryptography.** Every asymmetric algorithm ruix uses must be post-quantum. During the transition, use hybrids with a classical algorithm, so security holds if either part holds.

### Phase 14: Store, daemon and trust hardening

**Scope:** Make the shared daemon store safe for several users, and move ruix's signatures to post-quantum algorithms.

**Deliverables:**
- **Rename.** The PID 1 supervisor `ruix-init` becomes `steelman`. The R5 self-hosted build follows when its pinned ruix commit moves.
- **An unprivileged daemon, the default.**
  - `ruix daemon` runs as a `ruix-daemon` account that owns `/ruix/store` (Guix's preferred mode).
  - Builds run in user namespaces under that account.
  - Root is needed only to create the account and the per-user profile directories, which happens when accounts are set up.
  - The daemon is the one writer of the system store; every store change, GC included, goes through it.
- **GC coordination.**
  - Each connection protects the paths it is using or has just built (temporary roots), and GC never collects them.
  - `build` takes the roots to register as part of the same request.
- **Hung builds.**
  - A watchdog kills a build's process group after `--max-silent-time` with no output, or after `--timeout` overall.
  - A client disconnecting cancels its build.
  - Per-derivation build logs are kept (`ruix build --log-file`), with `--keep-failed` and `--keep-going`.
  - A command lists running builds and their clients, like `guix processes`.
- **Downloads.**
  - Downloads run as the daemon's unprivileged account, never as root.
  - Pinned sources are mirrored, content-addressed by SHA-256, to the substitute releases, and fetched from there when upstream fails.
  - New source kinds: Git sources and hashes over whole directories (`ruix-tree-v1`).
  - Archives are unpacked inside the build sandbox, not in the `ruix` process.
  - TLS key exchange is post-quantum where the TLS library allows it. ruix's rustls uses the `ring` backend, and changing it affects the R5 self-hosted build, so the choice is part of this phase.
- **Post-quantum signatures.**
  - Substitutes are signed with a hybrid Ed25519 and ML-DSA key; both signatures must verify. A new CI key replaces `ruix-github-1`.
  - Channel commits are signed with OpenSSH 10.6's hybrid `mldsa44-ed25519` keys (ruix's own `ssh-keygen` signs; `ruix pull` verifies), with a recorded key rotation for the `ruix` and homelab channels.
  - System images get `mldsa44-ed25519` SSH host keys, and `ruix deploy` keys use the same type. OpenSSH already uses post-quantum key exchange (`mlkem768x25519-sha256`).
  - Which ML-DSA library to use is decided in this phase. The candidates are libcrux (the implementation OpenSSH uses) and RustCrypto's `ml-dsa`, which has not been independently audited.
- **A store verification command:** `ruix store verify [--repair]`.

**Gate:**
- In the QEMU daemon system, no build process runs as host root.
- A GC run between a client's build and its root keeps the output.
- A silent build is killed by the watchdog.
- A source whose upstream URL is gone is fetched from the mirror.
- Substitutes and channel commits that carry only a classical signature are refused.

Gate passed 2026-12-10:
- **QEMU:** `bootstrap/test-qemu-daemon.sh` on the kernel with user namespaces (`docs/phase14-records/hardening-gate.log`). Builds run as `ruix-daemon`; a silent build is killed; archives unpack in the sandbox; the source mirror serves a package whose upstream is gone; SSH is post-quantum.
- **Channels:** `bootstrap/test-channel.sh` refuses classical commit signatures after the hybrid introduction.
- **Substitutes:** every release is re-signed with ML-DSA-65 + Ed25519, and R2.12 builds from them with only that key trusted. Classical substitute keys are refused at parse (unit tests).

Not done:
- Concurrent builds.
- Offloading.
- Mirroring Git sources.

### Phase 15: `operating-system` and services

**Scope:** A full system definition in Steel, modelled on Guix's `operating-system` structure, with a service framework.

**Deliverables:**
- **An `operating-system` form.** Fields for:
  - host name, time zone and locale;
  - kernel and kernel arguments;
  - bootloader;
  - file systems, mapped devices and swap;
  - users and groups;
  - substitute servers and keys;
  - services.

  It is lowered to the static manifest, and the gates switch to it from JSON.
- **Service types with extensions,** as in Guix. Services contribute accounts, `/etc` files, activation steps and `steelman` entries, and the form folds them together. Manifest activation actually runs.
- **Non-root services.**
  - Each service runs as its declared user and group, with its own account.
  - Sandboxing: no new privileges, an empty capability set, a private `/tmp` and a read-only system.
  - Running as root is an explicit opt-in.
- **Out-of-store secrets.**
  - A secret is declared by path, owner and mode. Its contents never enter the store or the manifest.
  - `ruix deploy` sends secrets over SSH into a RAM-only `/run/secrets`.
- **`steelman` lifecycle.**
  - Orderly stop in reverse dependency order, then a read-only remount and unmount.
  - `poweroff`, `reboot` and `suspend`.
  - `restart` and service actions on the control socket.

**Gate:**
- The homelab system, written as an `operating-system`, boots in QEMU.
- cyhm runs as its own account.
- Its token is readable only by that account and is absent from the store.
- A reboot leaves the root file system clean.

Gate passed 2026-12-11 (`bootstrap/test-qemu-homelab.sh`,
`docs/phase15-records/homelab-gate.log`; reference
`docs/operating-system.md`). Deferred: mapped devices (with LUKS), a system
profile of several packages, encrypted secrets in the channel.

### Phase 16: Core system services

**Scope:** What a real homelab machine needs to boot and run unattended.

**Deliverables:**
- **Networking:** static networking and DHCP services (DHCP using BusyBox `udhcpc`), replacing the initramfs's hard-coded address.
- **Time:** an NTP service.
- **Logging:** system logging with size-based rotation.
- **SSH:** an OpenSSH service type.
- **File systems:** file systems beyond the root, with fsck at boot.
- **Substitutes:** substitute configuration as part of the system.
- **System generations:**
  - `ruix system delete-generations`, which refuses the current and booted generations, with boot-partition pruning;
  - `ruix system list-generations` and `roll-back`;
  - a downgrade check on `switch` and `deploy`;
  - channel commits recorded in `ruix system describe`.

**Gate:** a QEMU machine with a DHCP-configured network, NTP, rotated logs and a second data file system is deployed, switched and rolled back, and old generations are deleted with the boot partition pruned.

Gate passed 2026-12-11 (`bootstrap/test-qemu-services.sh`,
`docs/phase16-records/services-gate.log`; reference
`docs/operating-system.md`).

### Phase 17: Security maintenance

**Scope:** Find vulnerabilities automatically and ship fixes quickly.

**Deliverables:**
- **CVE checks for system packages.**
  - Each package records the name and version that vulnerability databases know it by.
  - `ruix lint --cve` queries OSV and NIST's National Vulnerability Database.
  - Vendored patches named after a CVE count as fixed.
  - A scheduled CI job reports new matches.
- **Grafts that reach dependants.**
  - A package's `replacement` field is applied automatically by an evaluator pass to every dependant (as Guix's `cumulative-grafts` does), with `--no-grafts` to opt out.
  - `ruix lint` and `ruix system describe` warn when a closure still contains a replaced or vulnerable package.
  - Static linking limits what a graft can fix: code compiled into another binary needs a rebuild, which CI publishes as substitutes.
- **Reproducibility checks:**
  - `ruix build --check` rebuilds and compares with the existing output;
  - `ruix challenge` compares local outputs with the substitute servers;
  - the R4 reproduction workflow is compared automatically.
- **Builds run test suites:** a check step in the shared build templates.

**Gate:**
- A known CVE in a pinned system package is reported.
- A graft applied to a library reaches its dependants without naming them.
- `ruix challenge` reports a deliberately tampered substitute.

Gate passed 2026-12-11 (`bootstrap/test-security.sh`,
`docs/phase17-records/security-gate.log`; reference
`docs/security-updates.md`).

### Phase 18: Documentation

**Scope:** Documentation for people and for agents, now that the
command-line interface and the system form have settled (decided
2026-12-11). LLM agents are expected to write most package definitions,
so the agent-facing guide is a first-class deliverable.

**Deliverables:**
- **A manual for people** (mdBook): installation, concepts (store,
  derivations, generations, rollback, substitutes, channels, secrets), a
  cookbook of homelab tasks, the `operating-system` and service reference,
  and the recipe-writing guide.
- **A command reference generated from the CLI definitions**, so it cannot
  drift.
- **An agent guide to writing packages:** recipe conventions, worked
  templates for the common build styles, the validation loop (`ruix
  check-recipes`, `ruix lint`, `ruix build`, reading `ruix log`), common
  failures and their fixes, and what an agent must not do (literal store
  paths, network in builds, unpinned sources). Concise, example-led, and
  checked by CI (its examples are evaluated).
- **Hosting:** publish the manual with GitHub Pages (free for public
  repositories), built and deployed by a GitHub Actions workflow on every
  push to `main`.

**Gate:**
- The manual builds in CI and is published on GitHub Pages.
- The command reference is generated, and CI fails if it is stale.
- An agent given only the agent guide writes a new package recipe that
  passes `ruix check-recipes`, `ruix lint` and `ruix build`.

The agent gate passed 2026-12-11 (`docs/phase18-records/agent-gate.md`:
GNU time 1.10). The manual builds in `docs.yml`, which also checks the
command reference and publishes to GitHub Pages.

### Phases 19–26 (agreed 2026-12-11, before the homelab review)

The order the maintainer and Claude agreed after Phase 18. Each phase gets
its scope and gate written out when it starts. The long-term direction (ruix
as an orchestrator of WebAssembly services, optional) is in
`docs/design-decisions.md`, "Direction".

- **Phase 19: tests in builds** (done 2026-12-11). Test suites run inside
  the package's build, as Guix's build systems do: a failing test fails
  the package. Not running them takes an explicit reason. The recorded
  bootstrap packages keep their separate `-check` derivations.
- **Phase 20: glibc and dynamic linking.** Decided: glibc and dynamic
  linking for packages, as Guix does: glibc built from source on the
  bootstrap chain, a GCC targeting it, library paths fixed to store paths
  (RUNPATH) and checked at build time; static pure-Rust builds for ruix's
  own programs; a linkage report (static or dynamic, and against which
  libraries) for every output; `gnu-package` builds against glibc.
  *Gate:* the `glibc` chain stage (`scheme/chains/glibc.scm`) builds glibc
  2.44 and a GCC 13.4.0 for it from R2.12 and R3, and its C and C++ check
  program runs; Hello and time build with `gnu-package`, pass their test
  suites, are reported dynamic against glibc by `ruix linkage`, run from
  the store, and have closures of themselves and glibc alone.
- **Phase 21: build systems.** CMake, Meson, Python, Go and Cargo, each
  with its language's test convention. Node is deliberately left out for
  now (its dependency ecosystem's security record).
  *Gate:* one worked example per build system builds from its pinned
  sources with its test suite passing in the build, runs, and has the
  expected closure: `json-c` (CMake), `fribidi` (Meson), `ripgrep`
  (Cargo, static), `python-idna` (Python, pytest), `age` (Go, static, on
  Go bootstrapped from Go 1.4); Hello still builds. Rust crates and Go
  modules are pinned by `ruix import crates` and `ruix import
  go-modules` (each module file checked against `go.sum`). The
  `build-systems` CI stage builds and publishes them.
- **Phase 22: service isolation as lightweight containers.** Strengthen
  the per-service sandbox towards what `guix shell --container` and
  Guix's least-authority wrappers give, as strictly as practical: PID,
  network, IPC and UTS namespaces, only the service's closure visible,
  cgroup resource limits, seccomp filters; services declared in the system
  and composed as containers. A reverse proxy service (Rust, with
  post-quantum TLS) in front of them, with certificates from a separate
  ACME DNS-01 client service (the proxy never holds DNS credentials).
  *Gate:* `bootstrap/test-qemu-containers.sh` boots the server kernel
  (memory cgroups) with services as containers under `steelman`: a probe
  sees itself as PID 2, its own host name, only loopback, only its store
  closure and declared paths, read-only, under the seccomp filter; memory
  and task limits are enforced (an OOM kill, a refused fork); a Python
  backend on a Unix socket in a container without network holds exactly
  its closure, and `ruix-proxy`, in its own container, serves it over TLS
  1.3 with X25519MLKEM768 and refuses classical-only clients. `ruix-acme`
  obtains a wildcard certificate from Pebble (Let's Encrypt's test CA)
  through DNS-01 with a Cloudflare stand-in, and the proxy serves it
  (`cargo test -p ruix-acme --test pebble`).
- **Phase 23: WebAssembly services.** Wasmtime packaged; a service type
  for WebAssembly components, granted only declared files, sockets and
  secrets, running inside a Phase 22 container.
  *Gate:* ruix builds a WebAssembly toolchain from R4's sources (LLVM with
  the WebAssembly target, clang and lld; wasi-libc; rustc 1.98.1 with the
  `wasm32-wasip2` standard library and `wasm-component-ld`) and with it a
  Rust HTTP component (`scheme/packages/hello-http.scm`);
  `bootstrap/test-qemu-wasm.sh` serves that component with
  `wasm-service-type` (ruix-wasm in a container with no network) behind
  ruix-proxy, and through the proxy it reads and writes only its granted
  directories, sees only its granted environment, cannot open sockets or
  send HTTP requests, and is stopped by its memory and time limits.
  `cargo test -p ruix-wasm` checks every grant from inside test components.
- **Phase 24: network security.** A declarative nftables firewall service;
  WireGuard with Rosenpass (post-quantum key exchange, in Rust); mesh
  coordination reviewed then (innernet, or declared peers). Yggdrasil is
  set aside (classical-only cryptography). Scope (2026-12-17):
  - **Packages** (`scheme/lib/network-security.scm`, CI stage `services`):
    - nftables 1.1.7 with libmnl and libnftnl;
    - wireguard-tools;
    - Rosenpass 0.2.3, with liboqs's bindings declared instead of
      generated, and KyberSlash fixed;
    - nf_tables and WireGuard built into the server kernel.
  - **Service types** (`scheme/lib/services/network.scm`):
    - `firewall-service-type`: rules declared and extended by other
      services, loaded before services start, failing closed;
    - `wireguard-service-type` with Rosenpass.
  - **Mesh:** declared peers (`docs/mesh-review.md`).

  *Gate:* `bootstrap/test-qemu-network.sh` boots two machines on the
  server kernel on a private LAN. Each has the firewall and a WireGuard
  interface to the other with Rosenpass. The checks:
  - **Firewall:** the ruleset holds the WireGuard and Rosenpass ports its
    extensions added. A port allowed only on `wg0` is dropped (and logged)
    over the LAN while ICMP passes.
  - **Before Rosenpass:** with one machine given a Rosenpass key pair its
    peer does not know, no key is exchanged and the tunnel carries no
    traffic, since the two sides keep different random preshared keys.
  - **After Rosenpass:** once both machines have their keys, the
    exchanged key is the preshared key on both sides. Traffic and the SSH
    port pass through the tunnel, and Rosenpass runs as its own account
    with only `CAP_NET_ADMIN`.
  - **Key replacement:** two minutes later the key has been replaced on
    both sides, and the tunnel still works.

  Gate passed 2026-12-18 (`docs/phase24-records/network-gate.log`).
- **Phase 25: local infrastructure and hardware.** A local substitute
  server and builder for the homelab; the hardware-support check of the
  maintainer's machines (`bootstrap/hardware-report.py`; its reports stay
  private and out of the repository); firmware packages (blobs allowed);
  kernel modules as a separate output (loadable for desktops, locked
  after boot on servers); kernel support for what the machines need.
  Scope (2026-12-18), for a homelab whose ruix router sits behind the
  ISP's router (a forwarded WireGuard port), serves the LAN's DHCP and
  DNS, separates machines with VLANs, and lets remote devices in over
  WireGuard; the exact homelab configuration stays open, what is settled
  is that ruix supports the services it will need:
  - **Networking** (`scheme/lib/services/base.scm`): one service for
    several interfaces: links named by MAC address, VLANs and bridges,
    static addresses and routes, a DHCP client on chosen interfaces, and
    IP forwarding.
  - **Firewall:** forwarding rules, masquerading (NAT) and port forwards
    in `firewall-service-type`.
  - **DHCP server and DNS resolver:** dnsmasq (DHCP, router
    advertisements, names for the LAN's machines) and Unbound (a
    validating recursive resolver), each a service type.
  - **WireGuard:** every peer must have a post-quantum preshared key,
    either exchanged by Rosenpass or a static secret (for devices that
    cannot run Rosenpass, such as phones). `ruix wireguard peer` makes a
    device's keys, its preshared key and its WireGuard configuration
    (with a QR code for phone apps), and prints the peer to declare.
  - **Hardware:** `hardware-report.py` also reports UEFI or BIOS; the
    server kernel builds in the drivers the maintainer's servers and
    router use (broad generic sets: Intel and Realtek Ethernet, NVMe, USB
    storage, SD/MMC); a desktop kernel with loadable modules as a
    separate output, and firmware packages (subsets of linux-firmware)
    for graphics, Wi-Fi and Bluetooth; servers lock module loading after
    boot.
  - **UEFI boot:** GPT images with an EFI system partition and a UEFI
    boot loader with a menu of generations, next to the existing BIOS
    boot; `ruix system install` and rollback work on both.
  - **Local substitutes and builds:** a substitute server service
    signing with its own (post-quantum) key, machines declaring which
    substitute servers and keys they trust, and the build host building
    for the others (`ruix deploy` already copies the closure).

  *Gate:* a QEMU router gate: a router on the server kernel with a WAN
  interface (DHCP from a stand-in ISP router), a LAN with a VLAN, DHCP and
  DNS for a LAN machine, NAT to the WAN, a port forward, and a road-warrior
  machine on the WAN reaching the LAN machine through WireGuard with a
  static preshared key (a peer with neither key is refused at
  evaluation) (`bootstrap/test-qemu-router.sh`). A UEFI QEMU gate boots an
  image through GRUB, selects a generation and rolls back, and boots the
  same image with BIOS (`bootstrap/test-qemu-uefi.sh`). A machine
  substitutes from a build host's substitute server and refuses an
  untrusted key (`bootstrap/test-qemu-substitutes.sh`). The hardware
  reports show no storage, network or platform driver missing from the
  server kernel on the servers and router (graphics, Wi-Fi and Bluetooth
  are the desktop kernel's), and none missing from the desktop kernel
  (with its modules) on the desktop; CI builds the desktop kernel, the
  firmware subsets and GRUB (stage `hardware`).

  Gates passed 2026-12-18 (`docs/phase25-records/`).
- **Phase 25b: dynamic DNS and moving endpoints** (added 2026-12-19). The
  router's public address changes (an ISP's DHCP, behind its router with
  or without its "advanced DMZ"), and machines away from home must follow
  it:
  - `dynamic-dns-service-type` (`ruix ddns`): keeps a name's A (and
    optionally AAAA) record at the router's public address, read from the
    WAN interface when it is public, else from an HTTPS address echo;
    updates only on change, over post-quantum-preferring TLS, with the
    provider's token a `/run/secrets` secret. Providers: deSEC (the
    default: free, DNSSEC), Cloudflare, and the dyndns2 protocol.
  - Split-horizon DNS: Unbound answers the router's public name with its
    LAN address, so machines at home do not depend on the ISP router's
    NAT loopback.
  - Endpoint re-resolution in `wireguard-service-type`, ruix's version of
    wireguard-tools' `reresolve-dns.sh`: a peer whose endpoint is a host
    name is looked up again while it has no recent handshake, and its
    endpoint changed when the address did (the interface comes up without
    waiting for DNS); Rosenpass, which looks its peers up once at start,
    is restarted when a peer's address changes.

  *Gate:* a QEMU gate (`bootstrap/test-qemu-ddns.sh`): a router publishes
  its WAN address under a name through a stand-in dyndns2 server; a remote
  machine's WireGuard and Rosenpass peer names the router by that name;
  the router's address changes, the record follows, and the tunnel (with
  a fresh Rosenpass key) works again without touching the remote machine.

  Gate passed 2026-12-19 (`docs/phase25-records/ddns-gate.log`).
- **Phase 26: CI.** Faster CI (evaluation, caching), and the design of a
  ruix-specific CI service in Rust (as Cuirass is for Guix). Scope (set
  2026-12-19 from measurements: `ci.yml`'s test job took 16 minutes, 5 of
  them `check-recipes`, both dominated by Steel evaluation in debug builds;
  a chain stage spent about 20 minutes restoring and saving a 17 GB store
  artifact of a 42 GB store, of which the `hardware` stage needed 51
  derivations' outputs):
  - Evaluation: dependencies optimised in dev and test builds (Steel is
    about 15 times slower unoptimised); one Steel engine per thread,
    copied for each evaluation instead of made (making one compiled
    Steel's prelude, most of a small evaluation); derivation IDs memoised
    while lowering; `check-recipes` evaluates its files in parallel.
  - Caching: on main, each chain stage starts from an empty store and
    substitutes only what it needs from the `substitutes-*` releases
    (which already hold every output, build-time tools included); no
    store artifact. A failed stage publishes what it built. Substitute
    lookups ask every server at once.
  - The design of the CI service: `docs/ci-service.md`.

  *Gate:* `ci.yml`'s test job takes under half its former 16 minutes; a
  chain stage on main runs without the store artifact, substituting its
  inputs from the releases; `docs/ci-service.md` is reviewed by the
  maintainer.

  Measured 2026-12-19 (`docs/phase26-records/ci-timings.md`): the test job
  takes about 3.7 minutes; a whole `chain.yml` run on substitutes passed,
  every stage in 1 to 4 minutes. The maintainer reviewed the design
  (2026-12-19): substitutes stay on GitHub releases for now, CI moves to
  the maintainer's machines before 1.0, private outputs are served by a
  substitute server that runs on any machine (devhost at first). Gate
  passed.

- **Phase 27: a graphical desktop** (added 2026-12-19; the Rust userland
  became Phase 28). The niri Wayland compositor on the desktop kernel:
  Mesa (radeonsi, with LLVM's AMDGPU target, and iris), libdrm, libinput
  and libevdev, libxkbcommon and xkeyboard-config, libdisplay-info,
  seatd (no logind), a libudev for libinput without systemd's udev
  (libudev-zero first, eudev if it falls short), pixman, cairo, pango,
  fontconfig, freetype, harfbuzz and fonts, D-Bus, PipeWire (audio and
  screen sharing), a login (greetd with a text greeter), and a terminal,
  a launcher and xwayland-satellite. Service types for seatd, the
  session and PipeWire. *Gate:* a QEMU desktop (virtio-gpu) logs in and
  starts niri, and a screenshot from it shows a terminal; CI builds the
  stack.

  Order (set 2026-12-19, with niri 26.04 and Mesa 26.3 as the targets):
  1. Build tools: pkgconf as `pkg-config` (the C build systems set
     `PKG_CONFIG_PATH` from the build inputs when it is one of them), and
     Rust programs linked dynamically against glibc (the standard library
     built for `x86_64-unknown-linux-gnu` by the source-built rustc, a
     `cargo-package` option): niri loads Mesa's libraries, which a static
     musl program cannot.
  2. Graphics: Wayland and its protocols, libdrm, libxkbcommon with
     xkeyboard-config, libevdev, mtdev, libudev-zero, libinput, seatd,
     hwdata and libdisplay-info, pixman, and Mesa without LLVM (radeonsi
     compiles shaders with ACO; virgl and softpipe; libelf, Mako,
     MarkupSafe and PyYAML to build it).
  3. Text: libpng, FreeType, HarfBuzz, Fontconfig, the DejaVu fonts, PCRE2,
     GLib, cairo, FriBidi and Pango.
  4. The session: niri (without its systemd and screencast features),
     foot (with fcft) as the terminal, fuzzel as the launcher, Linux-PAM and
     greetd with agreety; seatd and greetd service types; virtio-gpu in
     the desktop kernel. The gate.
  5. D-Bus, PipeWire and WirePlumber, Xwayland and xwayland-satellite;
     LLVM with Clang for llvmpipe, for iris (Intel: Mesa precompiles its
     shaders with its OpenCL C compiler, which needs Clang, libclc and the
     SPIR-V tools) and for niri's screencast (its PipeWire bindings need
     libclang to generate).

  Steps 1 to 4 done 2026-12-20; the gate passed (`bootstrap/test-qemu-desktop.sh`,
  `docs/phase27-records/`): in QEMU with a virtio GPU without 3D, agreety
  took a typed name and password, greetd started niri, niri started foot
  (the screenshot shows its window), and a password changed with `passwd`
  survived `ruix deploy` and a reboot. niri refuses software renderers;
  a ruix patch accepts them with `(niri-software-rendering)`, for virtual
  machines. Found on the way and fixed: ruix systems had no
  pseudo-terminals (`steelman` mounts `/dev/pts` now), glibc had no
  compiled locales (`glibc-locales-2.44`), the desktop kernel had no
  console on DRM devices, `ruix build --keep-going` dropped failures that
  happen before a builder runs, and ruix's HTTP client sent no User-Agent
  (sourcehut refuses such requests).

  Step 5 done 2026-12-21 (the same gate, extended; `docs/phase27-records/desktop-gate-step5.log`):
  LLVM 23 with Clang and the SPIR-V tools (Mesa's llvmpipe and iris),
  rustc on glibc (so bindgen works: niri's screencasting,
  xwayland-satellite), D-Bus, PipeWire and WirePlumber (QEMU's sound card
  found and playable by the person logged in), Xwayland with
  xwayland-satellite (an X program reached it), the Adwaita cursors,
  Compose tables, and a set-user-ID `passwd` for people's own passwords.
  Still to come: xdg-desktop-portal (programs asking niri to share a
  screen) and devices plugged in during a session.

- **Phase 28: a Rust userland** (plan approved 2026-12-22; done
  2026-12-23). Replace BusyBox on installed systems.

  *Policy.* The long-term aim is a system written entirely in Rust, so a
  Rust project is preferred even with a shorter track record than its C
  equivalent: ruix updates often and rolls back easily. C is used where the
  Rust project does not work well enough yet or where a failure would
  defeat the rollback itself (boot, the shell `ruix deploy` runs, file
  systems), and each case is recorded in `docs/non-rust-packages.md` with
  what could replace it.

  0. **`sshd` without `setgroups-shim`** (found 2026-12-22). The shim makes
     `setgroups` and `initgroups` do nothing and was meant only for
     demonstrations in user namespaces, but `openssh-service-type` preloads
     it into `sshd` on every system: `sshd` does not drop or set
     supplementary groups, so its privilege separation is weaker and people
     logging in over SSH do not get their declared groups.
     *Done 2026-12-22:* the service type takes no shim any more
     (`(openssh-configuration "core-profile" ...)`), nor do the examples or
     the homelab's system. The services gate checks that logins have exactly
     their declared groups, and that `sshd`'s process for connections not
     yet logged in has only the sshd group
     (`docs/phase28-records/step0-sshd-services-gate.log`).
  1. **Tracking, tools and shells.**
     - A declaration beside each recipe giving its language and, for
       anything but Rust, its replacement and status; `ruix lint` reports
       them over a system's run-time closure, CI fails when an example
       system contains an undeclared package, and the catalog's tables are
       generated from them. *As built:* the declarations are one data file,
       `security/languages.json`, and the command is `ruix languages`: the
       bootstrap recipes are also evaluated by the pinned `ruix` of R5,
       which does not know new recipe forms.
     - Remove the build tools from the desktop's closure (GCC, Python and
       others, listed in the catalog): GCC's run-time libraries become an
       output of their own.
     - uutils coreutils (all commands; only `echo` is built today),
       findutils, diffutils, grep and sed, with their test suites in the
       build. awk, tar, procps and util-linux from uutils where they pass
       the commands ruix uses, otherwise C. An editor and a pager. *As
       built:* none of uutils' awk, tar, procps and util-linux could do it
       yet, so gawk, tar, gzip, util-linux and iproute2 are in C, and procs
       (Rust) shows processes. The editor is Microsoft Edit, without search
       (it needs ICU, in C++); the pager is coreutils' `more`.
     - dash as `/bin/sh`. brush is packaged beside it and tried on every
       script ruix runs, on dash's behaviour in those scripts and on `ruix
       deploy`; it takes over when they all pass. Nushell as a login shell
       chosen per user; the POSIX shell stays the default. *Trial of brush
       0.5.0, 2026-12-23: failed* 8 of 25 comparisons with dash
       (`bootstrap/test-posix-shell.sh`, `docs/phase28-records/brush-trial.log`):
       signal traps do not run or ignore signals, `kill` without a signal
       sends SIGKILL, `kill $!` fails, `wait` loses exit statuses. dash
       stays; the trial is repeated with each brush release, and its virtual
       machine part follows once the comparison passes.
  2. **Time.** ntpd-rs in place of BusyBox's ntpd, with NTS servers by
     default, as its own account with only CAP_SYS_TIME.
  3. **Logging.** `steelman` reads `/dev/log` and `/dev/kmsg` and writes
     `/var/log/messages` with the rotation it already does for services.
     Parsing happens in an unprivileged child, never in PID 1.
  4. **Networking.** A new crate, `ruix-net`: a sandboxed service that sets
     addresses, routes, VLANs, bridges and names over netlink and takes
     DHCP leases, configured by the existing service types unchanged.
     iproute2 is packaged for people to use. Both BusyBox and the new
     service stay selectable until the router gate passes. *As built:* the
     service types moved to `ruix-net` in one change, committed only after
     the gates passed, instead of keeping two implementations.
  5. **The rest, and removal.** The service types' shell scripts become
     `ruix` subcommands or activation steps; ruix's own module loader and
     uevent listener; `passwd` from shadow-rs and `su` from sudo-rs. Then
     BusyBox leaves the default profiles. It stays in the initramfs, and as
     an optional rescue package.

  *Gate:* the example server, router and desktop systems have no BusyBox in
  their run-time closures (the initramfs is a boot file, outside them); the
  service, router, network, live-system and desktop QEMU gates pass on
  them, with these additions: ntpd-rs corrects a wrong clock over NTS, a
  DHCP lease is renewed and a hostile DHCP reply does not stop the service,
  a program's and the kernel's messages reach the log, a login with Nushell
  works, and a generation with BusyBox rolls back and forward to one
  without. The catalog matches what the systems contain.
  *Passed 2026-12-23* (`docs/phase28-records/`). dash rather than brush is
  `/bin/sh`, as step 1 records.

Then: a review of the maintainer's homelab, deciding what is rewritten in
Rust and what is packaged. No hypervisor: services run directly on one or
a few ruix machines behind a reverse proxy.

### Homelab readiness

**Proposed 2026-12-28, pending review.** No machines run ruix yet.
Use a dedicated server for a trial with disposable data. Keep the existing
servers, router and administrative desktop independent of the trial.
The [Phase 28 QEMU records](phase28-records/) cover service isolation,
firewall rules, VPN authentication and rollback. The trial would check
whether the actual hardware and services recover together. The final
1.0 gate below stays last.

#### What to demonstrate on the pilot

1. **Know what needs patching.** The [28 December scan](https://github.com/callam-graham/ruix/actions/runs/52238691762)
   checked 424 crates from ruix's lockfile and eight package identities
   against NVD. The [weekly job](../.github/workflows/cve.yml) selects
   R2 system and R6. Its green result leaves the wider system unassessed.
   The [baseline](../security/cve-baseline.txt) accepted 372 matches for
   Linux 6.12.121. The count alone cannot establish which apply. Review
   the kernel pin and record applicability, patch evidence and a review
   date for each exception against the server and desktop configurations.
   Compare weekly coverage with each generation's runtime closure, including
   the kernel, pinned application dependencies and prebuilt assets. Report
   gaps explicitly. Rehearse one update through to verifying the running
   version, rebuilding statically linked dependants where needed.
2. **Verify deployments.** Today [deploy and switch](../crates/cli/src/system.rs#L666)
   can warn and continue when the target manifest or channel history
   cannot be checked. Test a strict policy for managed machines that
   stops an unverifiable update before switching. Exercise first install
   and deliberate rollback separately. Rehearse signing key rotation,
   revocation and recovery with test keys.
3. **Recover after a power cut.** In the [homelab gate](phase28-records/homelab-gate.log),
   the service waited for its secret after reboot. Start the pilot with
   the deployment host offline. Verify that essential services recover
   unattended and that a missing secret keeps its service stopped and
   raises an alert. Check that access to deliver secrets does not depend
   on a VPN that needs those same secrets. Evaluate the encrypted secrets
   proposal under [Later](#later) and test independent console recovery.
4. **Restore onto a blank disk.** Rolling back a generation leaves mutable
   data in place. Schedule encrypted backups to independent storage, keep
   an offline or immutable copy and restore a consistent database and its
   files together. Verify records and file contents through the application.
   Record downtime and the age of the newest recovered data against limits
   agreed for each service.

#### Migration order

Use the [hardware check](manual/src/hardware.md) before installation.
Test storage, networking, firewall policy, monitoring and booting the
previous generation on the server. Keep machine reports private.
Record the tested revision, generation, results and outstanding issues
without credentials or identifying network details.

After 1.0 and a successful trial, start with a noncritical internal service.
Observe it through an update and reboot before moving stateful applications.
Keep a tested way back to the old host. Leave routing, DNS, VPN, backup
infrastructure and public services until recovery works independently of them.

Assess the [desktop](manual/src/desktop.md) separately. UEFI boot passed
in QEMU. Secure Boot and LUKS remain outstanding. Before moving personal
data or signing keys, demonstrate encrypted storage and recovery, session
locking, browser updates, suspend and resume, device hotplug and the daily
development workflow on the intended hardware.

### Final phase before 1.0: the whole chain from the seed (added 2026-12-14)

This phase stays last, whatever phases are added before it; ruix reaches
1.0 when it passes, and the maintainer starts using ruix then.

Until then, CI builds incrementally. On main, stages normally start with
an empty store and download signed substitutes from earlier builds.
Artifact mode restores a cumulative store. A dispatch can start at a late
stage (`-f from_stage=<stage>`). Neither a successful incremental run nor
an empty store populated from substitutes proves a full rebuild from hex0.
`reproduce.yml` (hex0 to R2.12) and `reproduce-r4.yml` (hex0 to
rustc 1.98.1) cover only the start of the chain.

- Build every stage, from the hex0 seed through all application and desktop stages,
  in a fresh store: no restored store artifact, no substitutes, no source
  mirror other than the recorded sources. A `chain.yml` dispatch option
  for an empty store, or a `reproduce-all.yml`, one job per stage
  carrying only that run's store.
- Build it twice, on separate runners, and compare every output; then once
  with the source-built `ruix` and Bubblewrap from R5 (the fixed point).
  Record each differing output and either fix it or record why it differs.
- Re-record the reference outputs (`outputs.txt` for R2.12, R4 and the
  later stages) and `ruix seeds --json` for the whole closure.
- Publish the resulting outputs as the 1.0 substitutes, signed with the
  then-current key, replacing those built incrementally.
- Rerun every QEMU gate (Phases 5, 11, 14–17, 22, 23 and those added
  later) on the fresh outputs.
- CI hosted on the maintainer's own machines (added 2026-12-19): the CI
  service of `docs/ci-service.md` builds the chain and publishes the
  substitutes; `chain.yml` remains only as an occasional check.

*Gate:* two independent from-seed builds of the whole chain agree (or
every difference is explained), the source-built tools give the same
outputs, every QEMU gate passes on them, the 1.0 substitutes are
published from them, and the ruix CI service builds the chain.

### SurrealDB (added 2026-12-12, started alongside Phase 23)

SurrealDB (Rust) is the main backend database for apps written for ruix
(the maintainer's choice). Its licence is the Business Source License
1.1, not an open-source licence: any use except offering it to third
parties as a database service, becoming Apache 2.0 four years after each
release (4.0: 2030-11-03).

- **Package:** `surrealdb-4.0.2` with `cargo-package` (static musl, the
  `surreal` binary), its 986 crates pinned by `ruix import crates` and
  checked by `ruix lint --cve --cargo-lock`. Version 4 needs no RocksDB
  (storage is SurrealKV, in Rust); its C code (aws-lc, ring, jemalloc,
  zstd, lz4) builds with the Cargo build system's GCC. Without the
  `scripting` feature at first (JavaScript functions in queries): QuickJS's
  bindings are generated by bindgen, which needs libclang; added once the
  toolchain provides it. Its tests run in the build (a subset, with the
  reason recorded, if the whole suite is impractical).
  Built by the `databases` stage of `chain.yml` (whole-program
  optimisation over 934 crates exhausts the 2-core, 10 GB development
  host); `scheme/chains/surrealdb.scm`.
- **Service type:** `surrealdb-service-type`: its own account, a container,
  SurrealKV storage in its data directory, the root password as a secret
  (SurrealDB reads it only from an argument or the environment, so the
  service reads the file and passes it on), a memory limit.
- **Reaching it:** SurrealDB listens only on TCP, and a container without
  `(host-network)` has only its own loopback. Until containers can share a
  private network (or reach a Unix socket that forwards to it), the
  database and its clients use the machine's network on `127.0.0.1`. An
  app whose data is its own can instead embed SurrealDB as a library (the
  `surrealdb` crate with SurrealKV) and keep the database in its data
  directory, as with SQLite, and needs no database service.
- *Gate:* the package builds from its pinned sources with its tests, runs
  (`surreal version`, a query through `surreal sql` against a SurrealKV
  database), has a closure of itself alone, and a QEMU machine runs it
  with `surrealdb-service-type`: an app container reaches it, the data
  survives a restart, and it refuses requests without the root password.
  *Passed 2026-12-23* (`bootstrap/test-qemu-surrealdb.sh`,
  `docs/surrealdb-records/gate.log`).

### What the apps need

See the [private application transport research brief](application-transport-research.md)
for in-person enrollment and remote access for Selah, Imago and Epistle.

Apps written for ruix (the maintainer's own services, following the
manual's "Building apps for ruix") record here what they need from ruix
that it lacks, naming the app and why. Phases are planned with this list
in view, so the apps' needs become ruix features rather than workarounds
in an app. Expected from the planned apps (added 2026-12-12; a media
server, a photo manager and an agent harness, each in its own repository):

- device access for containers (GPU and hardware video acceleration) and
  large read-only media mounts (media server, photo manager);
- ffmpeg, and Rust programs linking C libraries through glibc with
  `cargo-package` (media server). The photo manager,
  [imago](https://github.com/callam-graham/imago), does without (2026-12-23):
  HEIC photos and stills of H.264 and H.265 videos are decoded by Rust
  libraries. It would need ffmpeg only to convert videos that a browser
  cannot play;
- a database: SurrealDB (above) is the main one; containers sharing a
  private network, or Unix sockets, so a database's clients need not use
  the machine's network (all three);
- the `wasm32-unknown-unknown` target, wasm-bindgen and Trunk, to build web
  interfaces written in Rust (media server and photo manager:
  `selah-web-0.1.0` and `imago-web-0.1.0` are prebuilt binary sources until
  then);
- ML inference at run time (photo manager: faces, search): a second, optional
  container that only talks to the first, with models as pinned sources, and
  a GPU if there is one;
- WebAssembly components as sandboxed tools and plugins, sharing the grant
  model of `ruix-wasm` (agent harness);
- HTTP/2 to clients through the proxy, and WebSocket serving for
  components once WASI allows it (all three).

### Later

- Encrypted secrets in channels, agenix-style. They are written in Rust, using a post-quantum hybrid recipient: ML-KEM-768 with X25519, the format of age's `mlkem768x25519` recipient. Each machine has its own recipient key, and secrets are decrypted on the target machine into `/run/secrets`.
- Per-user services: a per-user `steelman`, like Guix Home's per-user Shepherd.
- aarch64.
- Secure Boot and LUKS.
- Concurrent builds with per-path locks.

### Documentation (from R5 onward, alongside the phases)

User-friendly documentation, written once the command-line interface
settles after R5 and R6 (earlier text would need rewriting):
- a manual in mdBook, published with GitHub Pages: installation, concepts
  (store, derivations, generations, rollback, substitutes), a cookbook for
  common homelab tasks, and the recipe-writing guide;
- a command reference generated from the CLI definitions, so it cannot
  drift;
- each phase's gate includes the documentation of what it added;
- an agent-oriented guide to writing packages (decided 2026-12-11: LLM
  agents are expected to write most package definitions): recipe
  conventions, worked templates, and the validation loop (`ruix
  check-recipes`, `ruix lint`, `ruix build`), with common failures and
  their fixes. This is Phase 18, with the manual.

## Substitute hosting options

GitHub can host the substitutes themselves, not only the recipes:

| Option | Limits (GitHub's documentation) | Fit |
|---|---|---|
| **Release assets** | each file under 2 GiB, up to 1000 per release; no limit on total size or download bandwidth | **good**: plain HTTPS downloads, so a client needs no special protocol; large outputs split into parts; one release per published batch |
| **Container registry (GHCR)** | free for public packages, no stated limits | good: content-addressed blobs suit store outputs, but clients must speak the OCI registry protocol (an anonymous token exchange first) |
| **GitHub Pages** | site at most 1 GB, about 100 GB a month of bandwidth (soft limit) | too small for outputs; suitable for the documentation |
| **Actions artifacts** | expire (at most 90 days), and downloads need a GitHub token | not suitable for clients; fine for CI hand-off (as now) |
| **Git LFS** | metered storage and bandwidth | not suitable |

How Guix does it, for comparison: Guix runs its own build farms, on
donated and sponsored hardware. `ci.guix.gnu.org` (built by Cuirass) and
`bordeaux.guix.gnu.org` (built by the Build Coordinator, on separate
infrastructure) are the default substitute servers, each with its own
signing key, and both build the whole package set continuously for several
architectures. They serve substitutes with `guix publish`, a dynamic server
that answers per-output queries; anyone can run it to share their own
builds. `guix challenge` compares the outputs different servers (or a local
build) give for the same derivation, and `guix weather` reports substitute
coverage. ruix's plan maps onto this: GitHub's runners are the build farm,
`ruix publish` writes static files (so any static host works, with no server
to run), the two-run reproducibility check is a challenge between two
builds, and a `ruix challenge` command comparing servers and local builds
can follow. The difference in scale: Guix's farms build everything, ruix's
CI builds what its chain workflows cover.

Recommendation: **release assets** for the archives and info documents, with
the URL layout above kept host-independent, so a homelab mirror (or GHCR,
or another server) can be added later as just another URL. A homelab
mirror also keeps a copy if GitHub's terms change.

Trust: substitutes built on GitHub's runners are only as trustworthy as
those runners and the signing key. The reproducibility checks (two
independent GitHub runs, and periodic rebuilds on the homelab) are what
make it reasonable to accept them; the gate requires a local spot check.

## Decisions (2026-12-03)

- Substitute hosting: GitHub release assets, behind host-independent base
  URLs (the user leans this way; a homelab mirror can be added later).
- Signing key custody: a GitHub Actions secret; CI signs what it builds.

- Roadmap approved (2026-12-08), with the phase order as proposed:
  substitutes, channels, user profiles, live operations, then breadth.

## Open questions

1. Which homelab services should Phase 12 package first? Answered
   2026-12-09: can-you-hear-me first, in a private `ruix-homelab` channel.
2. Run the Phase 10 OCI image under a container runtime on the homelab
   itself (the gate ran it under Docker and Podman on a GitHub runner;
   the development LXC container has neither). Deferred, possibly until
   after Phase 13.

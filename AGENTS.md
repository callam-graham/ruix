# ruix project guidance

**Writing a package?** Follow [the guide for agents](docs/manual/src/agents.md)
(rules, templates, validation loop, error table); `gnu-package`
(`scheme/lib/build-system.scm`) covers configure/make packages, and
`scheme/packages/hello.scm` is the worked example. **Documentation** is the
mdBook manual in `docs/manual` (published to GitHub Pages by `docs.yml`).
Commands are described once, in `crates/cli/src/help.rs`: after changing a
command, update it and regenerate the reference with
`ruix help --markdown > docs/manual/src/reference/commands.md` (CI fails on
a stale one). New user-facing features get a manual section in the same
change.

ruix aims to be a declarative, reproducible Linux distribution and package
manager for servers and homelabs. Read [the plan](plan.md) and the pinned
[Guix manual](docs/reference/guix/README.md); Guix is the architectural
reference, but drop-in compatibility is not required.

Steel evaluates package and service definitions into versioned static IR; Rust
owns the store, builder, activation, and supervisor. Derivations declare their
builders and inputs. Generations retain built system configurations for atomic
profile selection and reboot-based rollback. Service composition is distinct
from the runtime service dependency graph; the Rust PID 1 supervisor does not
run Steel. Bootstrap begins with a recorded Buildroot and Rust seed and aims
later at self-hosting and a reduced binary trust root.

`ruix-connect` (`crates/connect`) is the experimental native client and grant
API. Use `Registry::ephemeral` for synthetic fixtures. Restore needs an
independent policy authority. Await revocation and rotation outside handlers.
Run `cargo test -p ruix-connect --test policy --test lifecycle` for the
policy and drain contracts. Its optional `private-tls` adapter is in memory only. No public listener,
production crypto adapter or Clatter dependency. Run `cargo test -p ruix-connect`
and `cargo test -p ruix-connect --features private-tls` on Linux with hybrid
OpenSSL. Check the grant model with `verus crates/connect/verification/grants.rs`
and the executable decision with `verus crates/connect/verification/admission.rs`
(see `crates/connect/verification/README.md`).
Run `python3 docs/application-transport/lab/udp.py` for the optional Linux
loopback capture in a fresh network namespace.
The independent delivery simulation runs with `cargo run --locked --manifest-path
docs/application-transport/delivery/Cargo.toml`. Keep research dependencies
out of ruix-connect.
In `docs/application-transport/delivery`, run `cargo test --locked`,
`verus verification/replay.rs` and `python3 compare.py` for the isolated
restart and transport comparison (Linux netem and hybrid OpenSSL).
Run `python3 stream.py`, `verus verification/policy.rs` and `python3 dependencies.py`
there for bounded streaming, policy verification and the dependency projection.
Run `python3 carriers.py` there for the isolated KCP and TCP performance
comparison. Run `cargo fetch --locked` then `python3 assure.py --rebuild`
for the Linux inventory and same-host release check. See
`crates/connect/SPEC.md` and `docs/application-transport/assurance.md`
before selecting a production dependency.
Run `verus crates/connect/verification/fixed.rs` for the test-only handshake
controller. In the delivery directory run `cargo test --locked --features smoltcp`
and `python3 carriers.py` with `--immediate`, `--embedded` or `--embedded --loss`
for the follow-up comparisons.
Run `verus crates/connect/verification/frame.rs` and the private-tls tests for
the candidate datagram fixture. Run `python3 recovery.py` and `python3 sustained.py`
in the delivery directory for sequence tracing and the WireGuard comparison
(Linux namespaces, kernel WireGuard, wg, ip, tc and Python 3.12+).
Run `python3 timers.py` in the delivery directory after `cargo fetch --locked`
for the disposable timeout experiment. The private-tls tests include the
[hybrid profile](crates/connect/HYBRID.md) with synthetic grants.
In the delivery directory run `python3 stress.py`, `python3 hybrid.py`,
`cargo test --locked --no-default-features --features tls,smoltcp --bin compare`
and `python3 ownership.py`. See `docs/application-transport/review.md` before
changing the transport or crypto dependencies.
Run `python3 reorder.py` and `python3 reorder.py --long` there for the hybrid
reordering study. From the root run `python3 security/dependencies.py` for
the CI inventory. See `docs/dependency-review.md` before updating it.
Run `python3 reorder.py --pace` in the delivery directory and
`verus crates/connect/verification/draft.rs` from the root. See
`docs/dependency-review.md` for the sized-chunks regression command and
remove the pinned recipe patches when the source pins include the fixes.
Run `python3 reorder.py --adaptive` in the delivery directory for the
rate comparison. Check test-only session limits with
`verus crates/connect/verification/limits.rs` and `cargo test -p ruix-connect draft::`.
Run `python3 changing.py` in the delivery directory for changing rates and
competing streams. Run `verus crates/connect/verification/controller.rs` for
the shared controller and `cargo test -p ruix-connect draft::wire` for framing.
Run `verus crates/connect/verification/wire.rs` for the header proofs and
`bash docs/application-transport/fuzz/run.sh` for coverage-guided tests.
See `docs/application-transport/providers.md` for the isolated Linux and
Android provider checks. Keep both research workspaces separate.
In `docs/application-transport/providers` run `cargo test --locked --release
--features rust` and repeat with `--features aws,rust` for the two-provider
known answers. Repeat with `--features aws,crux` for portable libcrux ML-KEM
and the three-provider cases. Check the independent vector with
`cargo run --locked --release --features aws,crux --example reference | cmp - draft0.txt`.
See `docs/application-transport/handshake.md`
for encrypted record tests and proof scope. In the provider directory run
`python3 network.py` for the isolated Linux UDP capture with netem.
See `docs/application-transport/datagrams.md` for the counter assumptions.
Run `python3 reliable.py` there for the post-confirmation smoltcp and KCP
comparison and `ANDROID_HOME=/path/to/sdk bash emulator.sh counter` for the
disposable Android Keystore probe (see `docs/application-transport/rollback.md`).
From the root run `verus crates/connect/verification/datagrams.rs`.
In the provider directory use `cargo test --locked --release --features integrated`
and `python3 integrated.py` for the draft over smoltcp (Linux namespaces and
netem). See `docs/application-transport/integrated.md` before changing the carrier.
In providers run `cargo fetch --locked` then `python3 recovery.py` for the
disposable smoltcp timeout comparison. The Rust provider tests include the
ordered stream simulation and Linux persistent ledger. From the root run
`verus crates/connect/verification/ordered.rs` (see `docs/application-transport/ordered.md`).

In providers, `python3 recovery.py` now compares Ruix 8 and 32 with both
smoltcp builds. Verify draft 1 with `cargo run --locked --release --features
aws,crux --example reference -- draft1 | cmp - draft1.txt` there and
`verus crates/connect/verification/freshness.rs` from the root. See
`crates/connect/FIXED-DRAFT-1.md` for scope.

In providers, run `python3 session.py` for the isolated draft 1 Ruix
transport with Linux netem. See `docs/application-transport/session.md`.

Run `python3 peers.py` in providers for independent Draft 1 processes,
control retries, bandwidth changes and TCP contention. See
`docs/application-transport/peers.md` for the isolated Linux setup.

In providers run `python3 congestion.py` for the split-queue matrix and
`PEERS_CONTROLLER=adaptive PEERS_CONTINUOUS=1 python3 peers.py` for sustained
TCP competition. See `docs/application-transport/congestion.md`. Verify
congestion and shutdown decisions with the ordered Verus command above.

Defer deployment of ruix-connect until at least Ruix 1.0. In the isolated
providers workspace run `cargo test --locked -p ruix-transport`,
`python3 bursts.py` and `python3 congestion.py --long` for the standalone
ordered stream, erasure and TCP sharing trials. See
`docs/application-transport/burst-recovery.md`. The ordered Verus harness
uses `docs/application-transport/providers/transport/src/policy.rs`.
Run `python3 congestion.py --impaired` and
`PEERS_CONTROLLER=adaptive PEERS_RECOVERY=guarded python3 peers.py` in providers.
See `docs/application-transport/peer-review.md` for lifecycle checks.
Use `docs/application-transport/crypto-review.md` for Draft 1.
End-to-end Verus verification of the executable Connect security decisions
is the primary pre-1.0 security objective. The two-host plan is `docs/application-transport/roadmap.md`. The isolated
peer uses the SurrealKV witness fixture. Check the combined model with
`verus crates/connect/verification/authority.rs` and run
`cargo test --locked --release --features rust freshness::authority` in
providers. Keep storage comparisons in the separate storage-probe workspace. In providers
run `VERUS=/path/to/verus bash review.sh` for the independent review checks,
`python3 congestion.py --multi` for timing and `python3 snapshot.py` to
package the source subset and checksums under the root target directory.

The workspace has `common`, `store`, `substitute`, `channel`, `source`, `builder`,
`evaluator`, `activator`, `supervisor`, and `cli` crates. `scheme/` holds future Steel definitions;
`tests/` holds integration fixtures. The [initial contracts](docs/contracts.md)
and [test seed](docs/test-seed.md) describe the implemented Phase 1 contracts
and test fixture. The [Phase 2 guide](docs/phase2.md) describes Steel
modules and CLI commands. [Bootstrap notes](bootstrap/README.md) record
Phase 3 pins, provenance, and remaining work. The [Phase 6 recipe plan](docs/phase6-selfhost.md)
records the current self-hosting sequence and seed boundary. Network-enabled
fixed-output fetch derivations use IR version 3; ordinary builds remain offline.

Phase 6 is closed as superseded by Phase 7 (2026-12-08; closing entry in
`plan.md`). Phase 7 (Guix-style source bootstrap) is complete (2026-12-08): every
output is built from pinned sources starting at the stage0 hex0 seed, and
the SDK-era Phase 3–6 entry points are retired. Phases 8–13 (8–12 approved
2026-12-08; Phase 11 gained the shared daemon store and Phase 13, the final
Guix comparison, was added 2026-12-09; detail in
`docs/roadmap-after-phase7.md`) are in the plan;
Phase 8's gate passed (2026-12-09, `bootstrap/test-substitute-trust.sh`
checks tamper, signature and content-hash refusal and a local rebuild
against the published releases). Phase 9 (channels) passed its gate
(2026-12-09, `bootstrap/test-channel.sh` on the development host and the
`channel.yml` workflow): `ruix pull`, `describe` and `time-machine`, and
`--channel <name>` on the recipe commands, use authenticated Git channels
(`ruix-channel` crate, `docs/channels.md`; `.ruix-authorizations`, SSH-signed
commits, pull generations under the state directory); `ruix build` reads
`<config>/substitutes`. Tests: `cargo test -p ruix-cli --test phase9_channels`
(needs `git` and `ssh-keygen`). This repository is the `ruix` channel
(introduction in `keys/channel-introduction`): every commit on `main` must
be SSH-signed by a key in `.ruix-authorizations`; this checkout signs with
the development host's hybrid post-quantum `ruix-dev-2` key
(`ssh-mldsa44-ed25519`; repository-local Git config, with `gpg.ssh.program`
set to `~/.config/ruix/bin/ssh-keygen-pq`, ruix's OpenSSH 10.6 `ssh-keygen`
run from a copy of its store closure in `~/.local/share/ruix-signing`;
the classical `ruix-dev-1` signed its last commit at the rotation), and
GitHub web-interface merges would be refused by `ruix pull`. Phase 10 (user
profiles, `docs/profiles.md`) passed its gate (2026-12-09,
`bootstrap/test-user-profiles.sh` and the `profiles.yml` workflow with
Docker and Podman): `ruix install`, `upgrade`, `remove`,
`list-generations`, `roll-back` and `switch-generation` manage per-user
profiles in the user's own store (`<state>/store`, no root); packages are
`<module.scm>[:<root>]`; `ruix shell [--container]` runs commands through
unprivileged Bubblewrap with that store at `/ruix/store`; `ruix pack`
writes reproducible tarballs and OCI images. Tests: `cargo test -p ruix-cli
--test phase10_profiles` (needs `rustc` and Bubblewrap). Phase 11 (live
systems, `docs/live-systems.md`) passed its gate (2026-12-09, QEMU scripts
`bootstrap/test-qemu-live.sh`, `test-qemu-daemon.sh`,
`test-qemu-installer.sh`): images carry a real store at
`/ruix` and `/sbin/ruix` (`ruix image --ruix`); `steelman` takes `reload
<manifest>` on its control socket (`/run/ruix/ctl.sock`); `ruix system
switch`, `ruix deploy` (with `ruix store missing` and `ruix system
receive`) and `ruix daemon` (shared store, per-user roots and profiles
under `/ruix/var/profiles/per-user`). A static musl `ruix` needs
`x86_64-linux-musl-gcc` (on the development host, put
`~/.local/musl-tools/bin` on PATH). QEMU gate scripts hard-link the source
store: only make copied directories writable when cleaning up. Phase 12
(`docs/security-updates.md`) passed its gate (2026-12-09,
`bootstrap/test-qemu-homelab.sh`):
the `graft` builtin and `ruix system describe`; `ruix lint [--cve]
[--cargo-lock F]`, `ruix refresh`, `ruix import crates` (use it instead of
`gen-crate-sources.py`); `channel:<name>/<path>` imports
(`RUIX_CHANNEL_PATH=name=dir` for checkouts); `ruix delete-generations`,
`ruix system install`, generation kernels and boot files from manifest
provenance (`kernel`, `initrd-busybox`, `image-tools`, `ssh-shim`); the
`ca-certificates` package. can-you-hear-me is public: its `cyhm-1.0.0`
package is in this channel (`scheme/lib/cyhm.scm`, `scheme/chains/cyhm.scm`,
from its GitHub archive). The private homelab channel lives at
`~/Projects/ruix-homelab` (cyhm's homelab configuration, service profile
and graft, importing `channel:ruix/scheme/lib/cyhm.scm`; private projects
go there), signed like this one. Phase 5's two-generation
QEMU reboot rollback gate passed. The [Phase 7 plan](docs/phase7-bootstrap.md)
records the trust-reduction ladder (R1-R6) from the
[Opus 5.5 review](docs/phase6-review-opus55.md). `ruix seeds [--json] <module.scm>`
reports a module's transitive seed closure with recorded provenance, and
`ruix seeds --inventory [--json]` lists every registered seed; the store
records seed origins (`fetch-source` URL or `import-seed` host path) in
`seed_origins`. Record before/after `ruix seeds --json` documents for each
Phase 7 reduction gate. Build plans are frozen at [IR v5](docs/ir-v5.md):
recipes are pure Steel libraries (`scheme/lib/`) and entry modules
(`scheme/chains/`) with `(import "...")`, plan `sources` that `ruix build`
fetches itself (retrying transient download failures after 10s, 60s and
300s, or `RUIX_FETCH_RETRY_SECONDS`), and the orchestrator `unpack` builtin. `ruix check-recipes`
rejects literal store paths and raw derivation IDs in every recipe. Phase 7
R1 retired the SDK-era entry points (`scheme/packages/`,
`bootstrap/examples/`, `bootstrap/prepare-*.sh`, `seed-manifest.toml`; last
present at commit 74618ea); the IR v4 recipes the tests use are fixtures in
`tests/fixtures/recipes/`. R2 follows live-bootstrap (pinned as a source archive in
`scheme/lib/live-bootstrap.scm`) as i386 code, since live-bootstrap supports
only x86 past Mes; builds need a host kernel with IA32 emulation.
`ruix build scheme/chains/r2.scm` goes from the hex0 seed to a static
native x86_64-musl GCC 13.4.0 (per-step entries: `stage0`, `mes`, `tcc`,
`kaem-tools`, `musl-boot`, `musl-tools`, `binutils-boot`, `gcc-boot`,
`gcc-deps`, `gcc-4.7.4`, `cross-x86_64`, `native-x86_64`).
`ruix build scheme/chains/r2-system.scm` (R2.12) continues with static
x86_64 build tools, the Phase 3–5 system packages (musl, BusyBox, zlib,
OpenSSL, OpenSSH, Linux headers), a helper-free `core-profile` and the
Linux 6.12.121 kernel (entries `tools-x86_64`, `system-x86_64`,
`linux-x86_64`). Security patches are vendored next to the build scripts
(`scheme/lib/bash/musl-1.2.6-security.patch` for every musl build,
`busybox-1.38.0-security.patch`), Guix-style, and listed in
`docs/security-updates.md` (the 2026-12-09 security update passed the
chain, a from-hex0 R2.12 re-record and the QEMU gates). Phase 13's report,
`docs/guix-comparison.md` (Guix master `173a766c`, detail in
`docs/guix-comparison/`), ranks ruix's shortfalls; its review (gate
passed 2026-12-10) approved Phases 14–17 in the roadmap. Phase 14 (store,
daemon and trust hardening) passed its gate (2026-12-10,
`bootstrap/test-qemu-daemon.sh` with `RUIX_BWRAP`, on the user-namespace
kernel; `docs/phase14-records/`): `ruix daemon` serves as `ruix-daemon`
(root changes its store only through it), temporary roots, watchdog
(`--max-silent-time`, `--timeout`), logs (`ruix log`), `ruix processes`,
`ruix store verify [--repair]`, source mirrors, sandboxed unpacking, Git
sources, post-quantum TLS and signatures (`ruix-crypto`; substitutes
`ruix-github-2`, channel key `ruix-dev-2`). Phase 15 (`docs/operating-system.md`)
passed its gate (2026-12-11, `bootstrap/test-qemu-homelab.sh` with
`RUIX_HOMELAB` and `RUIX_BWRAP`; `docs/phase15-records/`): the Steel
`operating-system` form and Guix-style service types (`scheme/core/system.scm`,
lowered by `crates/evaluator/src/os.rs`; entries in `scheme/systems/`, service
types in `scheme/lib/services/`), `ruix system build <os.scm> [--dry-run]`,
manifest version 2, services as their own accounts in a sandbox
(`crates/supervisor/src/sandbox.rs`), out-of-store secrets (`ruix deploy
--secrets`, `ruix secrets install`, ramfs `/run/secrets`), and the `steelman`
lifecycle (`crates/supervisor/src/system.rs`: boot setup, activation,
poweroff/reboot/halt/suspend, restart and actions; SIGTERM reboots as in
BusyBox). The homelab's system is `scheme/systems/homelab.scm` in the private
channel. Phase 16 passed its gate (2026-12-11,
`bootstrap/test-qemu-services.sh` with `RUIX_BWRAP`; `docs/phase16-records/`):
DHCP, static networking, NTP and syslog service types
(`scheme/lib/services/base.scm`), one-shot services,
rotated service logs, `check-with` fsck, `ruix system list-generations`,
`roll-back`, `delete-generations` (boot-partition pruning), `ruix system
manifest`, channel commits in provenance and the downgrade check
(`--allow-downgrades`). Version 2 systems configure their own network; the
initramfs sets an address only for version 1 manifests. Phase 17 passed its gate (2026-12-11,
`bootstrap/test-security.sh`; `docs/phase17-records/`): `security-identity`
declarations and `ruix lint --cve [--baseline security/cve-baseline.txt]`
against NVD (`crates/cli/src/cve.rs`), the weekly `cve.yml`, `(replacement
old new)` with automatic grafting of dependants (`crates/store/src/graft.rs`,
`--no-grafts`), `ruix build --check`, `ruix challenge`
(`crates/store/src/check.rs`), `system-check-step` test-suite derivations
(`scheme/chains/checks.scm`), and the R4 record comparison in
`reproduce-r4.yml`. Next: Phase 18, documentation for people and agents
(GitHub Pages). Phase 18 (2026-12-11): the manual (`docs/manual`), the generated
command reference, `gnu-package`, and the agent guide, whose gate (a fresh
agent packaging GNU time from the guide alone) passed. Phase 20 (2026-12-11): packages link dynamically against glibc 2.44
(`scheme/lib/glibc.scm`, chain `scheme/chains/glibc.scm`, CI stage
`glibc`); `gnu-package` uses the glibc GCC unless `(static-musl)`, and
`shrink-runpath` trims each output's RUNPATHs; `ruix linkage` reports how
outputs are linked. Phase 21 (2026-12-12): `cmake-package`,
`meson-package`, `cargo-package` (`scheme/lib/build-system.scm`),
`python-package` (`python-build-system.scm`, pytest chain in
`python-bootstrap.scm`) and `go-package` (`go-build-system.scm`, Go
bootstrapped from 1.4; `ruix import go-modules`), worked examples in
`scheme/packages/` (CI stage `build-systems`); builds see their inputs'
run-time closures, and `RUIX_SANDBOX_ETC=1` gives a build a minimal
`/etc`. Phase 22 (2026-12-12): services may run as containers
(`(container ...)`, `crates/supervisor/src/container.rs`: namespaces, a
root of only their recorded closure, cgroup v2 limits under
`/sys/fs/cgroup/services`, seccomp); `ruix-proxy` and `ruix-acme`
(`crates/proxy`, `crates/acme`; package `ruix-web-0.1.0` pinned to a ruix
commit in `scheme/lib/ruix-web.scm`, service types in
`scheme/lib/services/web.scm`); the server kernel
`linux-6.12.121-server` (memory cgroups); gate
`bootstrap/test-qemu-containers.sh`, and `cargo test -p ruix-acme --test
pebble` with `RUIX_PEBBLE` set to a Pebble output (`scheme/packages/pebble.scm`).
Phase 23 passed its gate (2026-12-14, `bootstrap/test-qemu-wasm.sh`;
`docs/phase23-records/`): `ruix-wasm` (`crates/wasm`, Wasmtime 51 embedded;
package `ruix-wasm-0.1.0` pinned in `scheme/lib/ruix-wasm.scm`) runs
WebAssembly components with exact grants; `wasm-service-type`
(`scheme/lib/services/wasm.scm`); the WebAssembly toolchain from R4's
sources (`scheme/lib/wasm-toolchain.scm`: `llvm-wasm-1.98.1`,
`wasi-libc-wasi-sdk-33`, built with `wasm-tools-1.244.0` from
`scheme/lib/wasm-tools.scm`, `rustc-1.98.1-wasm`; CI stages `wasm-llvm`,
`wasm-rust`, `wasm-services`) and `wasm-component-package`
(`scheme/lib/wasm-build-system.scm`, example
`scheme/packages/hello-http.scm`); gate `bootstrap/test-qemu-wasm.sh`.
`cargo test -p ruix-wasm` needs the `wasm32-wasip2` rustup target (else
its component tests skip).
Apps written for ruix (in their own repositories, packaged in the channel
that deploys them) follow `docs/manual/src/building-apps.md`: Rust-first,
including web backends and databases (Kotlin only in Android apps, where
they meet the operating system); a
WebAssembly component where the work fits, else a native container; what
they need from ruix goes in the roadmap's "What the apps need".
SurrealDB (`scheme/lib/surrealdb.scm`, CI stage `databases`) is the main
database for those apps, run by `surrealdb-service-type`
(`scheme/lib/services/surrealdb.scm`, example `scheme/systems/database.scm`;
gate `bootstrap/test-qemu-surrealdb.sh`, passed 2026-12-23,
`docs/surrealdb-records/`); `ruix lint --baseline` also takes crate advisory
IDs (`security/surrealdb-advisories.txt`).
selah, the media server (public, github.com/callam-graham/selah), is the
first of those apps packaged here: `scheme/lib/selah.scm`, service type
`scheme/lib/services/selah.scm`, example `scheme/systems/media.scm`, CI
stage `apps`. Its web interface is a prebuilt file of its release.
imago, the photo library (public, github.com/callam-graham/imago), is
packaged the same way: `scheme/lib/imago.scm`, `scheme/lib/services/imago.scm`,
`scheme/systems/photos.scm`, the same CI stage; gate
`bootstrap/test-qemu-imago.sh`, passed 2026-12-23 (`docs/imago-records/`).
Phase 24 (network security, `docs/manual/src/network.md`): packages in
`scheme/lib/network-security.scm` (nftables, wireguard-tools, Rosenpass
0.2.3 with `(crate-patches ...)` replacing oqs-sys's bindgen step and
fixing KyberSlash; CI stage `services`), nf_tables and WireGuard in the
server kernel, `firewall-service-type` and `wireguard-service-type` with
Rosenpass (`scheme/lib/services/network.scm`, example
`scheme/systems/vpn.scm`), declared peers (`docs/mesh-review.md`); gate
`bootstrap/test-qemu-network.sh` (two QEMU machines on a socket LAN)
passed 2026-12-18 (`docs/phase24-records/`). `steelman` creates `/dev/fd`
and `/dev/std*` at boot (Rosenpass passes keys to `wg` by `/dev/stdin`);
R5's pinned `steelman` predates this. Phase 25 (local infrastructure and
hardware, `docs/manual/src/router.md`, `hardware.md`, `build-host.md`):
`networking-service-type` (several interfaces named by MAC, VLANs,
bridges, DHCP per interface, forwarding), forward/NAT/port-forward rules in
the firewall, dnsmasq and Unbound (`scheme/lib/network-services.scm`,
`scheme/lib/services/router.scm`); every WireGuard peer needs Rosenpass or
a static `(preshared-key)`, and `ruix wireguard keypair`/`peer` make keys,
device configurations and QR codes; the desktop kernel with modules
(`scheme/lib/linux-desktop.scm`, kmod), linux-firmware subsets and
`scheme/lib/services/hardware.scm`; GRUB for UEFI (`scheme/lib/grub.scm`,
`(syslinux-bootloader tools grub)`; ruix writes `grub.cfg` from
`syslinux.cfg`); `ruix-daemon-service-type` and
`substitute-server-service-type` (`scheme/lib/services/ruix.scm`, `ruix
publish --all`, `ruix serve`); CI stage `hardware`. Gates
`bootstrap/test-qemu-router.sh`, `test-qemu-uefi.sh` and
`test-qemu-substitutes.sh` (`docs/phase25-records/`). CPU microcode
(`scheme/lib/microcode.scm`, the operating system's `(microcode (list ...))`)
is a `microcode-<hash>.cpio` per version on the boot partition (256 MiB since
2026-12-25), in front of the initramfs in each generation's boot entry; the
UEFI gate covers it (`docs/microcode-records/`). The maintainer's
hardware reports stay in `~/ruix-tmp/hw` (never committed). Phase 25b
(2026-12-19): `dynamic-dns-service-type` (`ruix ddns`: deSEC, Cloudflare,
dyndns2), `unbound-local-address` (split-horizon), and `ruix wireguard
watch` (re-resolves WireGuard peers named by host name and restarts
Rosenpass); gate `bootstrap/test-qemu-ddns.sh`. Phase 26 (CI,
2026-12-19): dependencies are optimised in dev and test builds (Steel is
about 15 times slower unoptimised), the evaluator copies one prepared
Steel engine per thread and memoises derivation IDs, `check-recipes` runs
in parallel, substitute lookups ask every server at once, chain stages
substitute instead of moving the store artifact; the CI service's design
is `docs/ci-service.md` (reviewed 2026-12-19: substitutes stay on GitHub
releases for now; CI on the maintainer's machines is a 1.0 goal). Phase 27
(the graphical desktop; steps 1–4 done, gate passed 2026-12-20; `docs/manual/src/desktop.md`): pkgconf
as `pkg-config` (`scheme/lib/pkgconf.scm`; the C build systems set
`PKG_CONFIG_PATH` when it is a build input), `cargo-package`'s
`(link-against-glibc)` (rustc and cargo on glibc, `rustc-1.98.1-gnu` in
`scheme/lib/rust-glibc.scm`, which such recipes import; CI stage
`desktop-rust`, after `desktop-llvm`'s LLVM 23, `scheme/lib/llvm.scm`) and `(extra-archives ...)`, the graphics,
text and session libraries (`scheme/lib/graphics.scm`, `text.scm`,
`session.scm`; `graphics-inputs` and friends add what `.pc` files
require), seatd and greetd service types (`scheme/lib/services/desktop.scm`),
account passwords (`(password "<crypt hash>")`, kept across activation and
boots when changed with `passwd`), chain entry `scheme/chains/desktop.scm`
(CI stage `desktop`) and gate `bootstrap/test-qemu-desktop.sh` (run it with
TMPDIR on the store's file system; `(niri-software-rendering)` for VMs
without 3D). `steelman` mounts devpts on `/dev/pts`; `glibc-locales-2.44`
holds the UTF-8 locales (LOCPATH). The glibc GCC is a cross compiler: it
ignores LIBRARY_PATH and finds libraries' libraries only by `-rpath-link`.
Phase 27 step 5 (done 2026-12-21, the desktop gate extended;
`docs/phase27-records/desktop-gate-step5.log`): D-Bus, ALSA, Lua, PipeWire
and WirePlumber (`scheme/lib/sound.scm`; `dbus-service-type`, a session
bus per login, `(session-pipewire)`), X11's client libraries
(`scheme/lib/x11.scm`; libX11's Compose tables for libxkbcommon),
Xwayland and xkbcomp (`scheme/lib/xwayland.scm`), xwayland-satellite and
the Adwaita cursors (`session.scm`), Mesa with LLVM (llvmpipe, iris) and
GLX, niri's screencasting, `privileged-program-service-type`
(`services/base.scm`; `steelman` mounts `/run/privileged` without nosuid) and `(device-group "snd"
"audio")` in kernel-modules. The evaluator lowers a shared `declarations`
group once (by its Steel list's address), so libraries included by many
others do not multiply a module's size. libudev-zero is patched to list sound cards
and PipeWire not to wait for udev's SOUND_INITIALIZED; kernel modules
are at /lib/modules through /run/ruix/modules (`/lib` is the profile's,
in the store; `steelman` refuses activation links into the store).
Phase 28, a Rust userland (approved 2026-12-22; `docs/manual/src/shells.md`,
steps and results in the roadmap): installed systems use `base-profile`
(`scheme/lib/userland.scm`, C programs in `userland-c.scm`; chain
`scheme/chains/userland.scm`, CI stage `services`): uutils' tools, dash as
`/bin/sh`, gawk, tar, gzip, util-linux and iproute2. BusyBox is only in the
initramfs, in the recorded `core-profile` (version 1 manifest gates) and in
gates as a test tool. ruix's own programs `ruix-net` (`crates/net`:
addresses, VLANs, bridges, DHCP) and `ruix-devices` (`crates/devices`:
modules, uevents) come from the pinned `ruix-base-0.1.0`
(`scheme/lib/ruix-base.scm`; when moving a pin, also update the copy of the
archive hash in `scheme/packages/hello-http.scm`). ntpd-rs keeps time over
NTS, `steelman` writes `/var/log/messages`, and `passwd` (shadow-rs) and
`su` (sudo-rs) come from `account-programs-service-type`
(`scheme/lib/services/accounts.scm`). An account's `shell` may name a
package (Nushell). brush replaces dash when
`bootstrap/test-posix-shell.sh <brush> <dash>` passes: run it with each
brush release. `ruix languages` generates the catalog's tables from
`security/languages.json`; describe a new package there. Tests of packages
that need other accounts, a network or a full system are skipped by name in
the recipe, with the reason.
Prefer Rust projects over C ones, even younger ones; every package that is
not Rust is listed in `docs/non-rust-packages.md` with its possible
replacement: update it in the change that adds or removes one.
Asymmetric cryptography must be
post-quantum (hybrids during the transition), and the installed system
with the daemon store is the priority over per-user stores. [Design decisions](docs/design-decisions.md) records where ruix
deliberately differs from Guix and NixOS; add an entry with each such
decision. The PID 1 supervisor is `steelman` (`crates/supervisor/src/bin/steelman.rs`;
renamed from `ruix-init` 2026-12-10; R5 builds `bin/steelman` from its
pinned commit `e9b7efd`, which also brings post-quantum signatures and TLS
(aws-lc builds with R5's GCC, using its pregenerated bindings and assembly). The
builder sets `RUIX_BUILD_CORES` (host value or available parallelism, not
hashed) in every sandbox; heavy R4 steps use it for `make -j`. Heavy
builds should set TMPDIR to a disk directory: /tmp may be RAM-backed. Adapted build scripts live in
`scheme/lib/kaem/` and `scheme/lib/bash/` and are read with the
`include-text` form; `live-bootstrap-check` derivations compare outputs with
live-bootstrap's published checksums. `bootstrap/test-source-chain.sh`
checks reproducibility (two fresh stores, or one against
`RUIX_REFERENCE_STORE`, or once against a recorded `outputs.txt` with
`RUIX_REFERENCE_OUTPUTS`; `RUIX_KEEP_STORE` keeps that build's store;
`RUIX_RECORD_ONLY=1` builds once and only records) and a
fetched-source-only seed closure; it needs network. The repository is
public at github.com/callam-graham/ruix (`origin`; commit as the account's
noreply address). `.github/workflows/ci.yml` runs fmt, check,
`check-recipes` and the workspace tests with Bubblewrap on every push;
`chain.yml` builds incrementally (R2.12 compared with the recorded gate
outputs, R3, R4 `r4-llvm.scm`, R4 `r4.scm`, ...), one 6-hour job per
stage; on main each stage starts from an empty store and substitutes its
inputs from the `substitutes-*` releases (`$RUIX_CONFIG_DIR/substitutes`,
Phase 26), and dispatch input `store: artifact` (or a branch) restores
and saves the cumulative `store` artifact instead (after a fix to a late stage, start there rather than replaying the
cached stages: `gh workflow run chain.yml -f from_stage=<stage>`; the
roadmap's final phase before 1.0 rebuilds the whole chain from the seed); `reproduce.yml` rebuilds R2.12 from hex0 in a fresh store monthly or
on demand (dispatch input `record` writes a new `outputs.txt` to commit
and verify with a second run after recipe changes); `reproduce-r4.yml`
builds from hex0 to rustc 1.98.1 in a fresh store (compare two runs'
`record-r4`; input `source_tools` builds with the source-built ruix and
Bubblewrap of `scheme/chains/r5.scm`, the R5 fixed point). R5's
`scheme/lib/ruix-self.scm` pins a ruix commit; regenerate
`scheme/lib/ruix-crates.scm` with `ruix import crates` when moving it
(check the lock file with `ruix lint --cve --cargo-lock` first). On main, `chain.yml`
publishes every store output no `substitutes-*` release has yet (each
stage's roots and runtime closures, and the build-time tools, so recipes
can build on the chain from substitutes alone) as signed substitutes to
the release `substitutes-<stage>` (`bootstrap/publish-substitutes.sh`,
key `ruix-github-1` in the RUIX_SUBSTITUTE_KEY secret, public key in
`keys/substitutes.pub`). The `ruix-substitute` crate holds the archive
(the canonical `ruix-tree-v1` stream behind content hashes), info
document, key and pack formats; `ruix build --substitute-urls "<url> ..."
--trusted-keys <file>` substitutes before building, `ruix publish` and
`ruix substitute-key generate` produce them (roadmap Phase 8,
`docs/roadmap-after-phase7.md`). Heavy builds run on GitHub (16 GB runners), not the 2-core
development host. `cargo test -p ruix-cli --test phase7_r2` checks the R2 entries
without building. `ruix gc` refuses a store
with no generation or `ruix root` roots unless `--allow-no-roots`, and
supports `--dry-run`. Phase 5 image choice:
Syslinux with SeaBIOS (legacy BIOS), using an MBR, FAT boot partition, and ext4
root. Image assembly installs Syslinux with mtools and `/usr/lib/SYSLINUX/mbr.bin`;
it uses `mke2fs -d` and does not mount loop devices. With `--tools
<image-tools-profile>` (`scheme/chains/r6.scm`, R6), `ruix image` and
`ruix image select` take every tool from the store instead (resolved
through `--store`); ruix writes the initramfs itself;
`bootstrap/test-qemu-boot.sh` takes `RUIX_IMAGE_TOOLS` and `RUIX_QEMU_INIT`. `bootstrap/test-qemu-boot.sh`
builds and boots two generations in one image, tests host SSH, selects gen1
with `ruix image select`, and checks mutable-data survival; run it with a fresh
`RUIX_QEMU_IMAGE` path and sufficient temporary space. QEMU uses TCG when
`/dev/kvm` is absent. Each image generation has its own root view under
`/ruix/generations/<id>` (accounts, `/etc` files, profile); the initramfs
installs the selected view and `steelman` applies its static files at boot.
The gate script takes its store, kernel, BusyBox and shim from `RUIX_*`
variables; it passed on 2026-12-02 with the R2.12 kernel, BusyBox,
`core-profile` and `setgroups-shim` outputs (TCG; record in
`docs/phase7-records/r2.12-system/qemu-gate.txt`);
mutable `/var/data` remains shared across generation rollbacks. Follow the phase
gates and update the plan's progress record and this file as scope or commands
change.
Validate changes with separate invocations of `cargo check --workspace`,
`RUIX_TEST_AMBIENT=secret CARGO_BUILD_JOBS=1 cargo test --workspace`, and
`cargo fmt --all -- --check`.
`ruix check-recipes` evaluates and validates package recipes without executing
derivations. Use focused behavior and failure tests for subsequent implementation.
Namespace demonstrations require a Linux host that permits the
necessary unprivileged namespaces; report unavailable capabilities explicitly.
The builder audits ELF interpreters and dynamic dependencies against declared
inputs and runtime mounts; run `cargo test -p ruix-builder` for its pure ELF
parsing and failure tests. Phase 3 isolated execution demonstrations also need
`/usr/bin/bwrap` and must report when it is unavailable.

Phase 4 currently has provisional version 1 `SystemManifest` and `ServiceSpec`
contracts in `ruix-common`. The store records immutable generation manifests,
provenance, retained listings, and per-generation GC-root symlinks; profile
selection atomically switches a profile link, with a test-root
`run/current-system` link resolving through it. Generation package identifiers
are associated with resolved store paths in `references.json` at creation.
Reachability GC traverses recorded output references from every retained generation root; `ruix gc`
accepts `--store DIR` and prints collected objects. `ruix-supervisor` has a testable runtime graph
engine for ordered startup/shutdown, child reaping, bounded restarts, log capture,
and state snapshots. Activation now stages accounts and static `/etc` configuration
before profile selection, and the supervisor has a mode-0600 Unix control socket
with a line client. `CommandSpawner` gives services separate process groups and
kills those groups for bounded cleanup. `steelman` is a Rust PID 1 executable
that reads a JSON manifest, serves the control socket, handles SIGTERM shutdown,
and drains managed and adopted children with `waitpid(-1, WNOHANG)`.
`bootstrap/test-pid1-supervisor.sh` demonstrates grandchild cleanup in an
unprivileged PID/mount namespace. See
`docs/phase4-runtime.md`, the bootstrap demonstration, and the current Phase 4
progress entry in `plan.md`.

# ruix compared with GNU Guix (Phase 13)

This is the Phase 13 report (`docs/roadmap-after-phase7.md`): an
evidence-based comparison of ruix with current Guix. It looks for what
ruix lacks, where its design differs and where it falls short. It is not
a plan to turn ruix into a Rust copy of Guix. The ranked shortfalls and
follow-up proposals below are **proposals for review with the
maintainer**; none is scheduled yet.

## Provenance

| | Guix master | Guix 1.5.0 (latest release) |
|---|---|---|
| Reference | commit `173a766c468d5e992c000f202337cadd1674815a` (2026-12-10, "gnu: trealla: Update to 4.0.36.") | tag `v1.5.0` |
| Archive | `https://codeberg.org/guix/guix/archive/173a766c468d5e992c000f202337cadd1674815a.tar.gz` | `https://codeberg.org/guix/guix/archive/v1.5.0.tar.gz` |
| Archive SHA-256 | `73d918eb9a94e22d057de45153e11e24dadd983d6edb10ec650a6110e1ce62d4` | `92953a8856987033e700d60b800ce1bf9d5047c205a117851f2e4212cb459032` |
| Files | 3,566 | 3,260 |

Notes on the sources:
- The archives were fetched on 2026-12-10 from the Codeberg repository, which is Guix's primary repository. Forge-generated archives are not guaranteed to be byte-stable over time; the commit ID is the durable reference.
- All Guix citations (`GUIX/path:line`) refer to the master commit.
- ruix citations (`RUIX/path:line`) refer to this repository at commit 824d3d1, the security update.

**Manual.** The pinned manual in `docs/reference/guix/` is the Guix 1.5.0 manual, and 1.5.0 is still the latest release, so it is kept unchanged. Master's `doc/guix.texi` has 60,409 lines against 55,680 in 1.5.0. Its node list adds nine nodes:
- Installation with a pre-mounted store
- Volunteer Run Mirrors
- Downloading a List of Channels
- Extending Guix
- Authorization Services
- DAV Services
- home-environment Reference
- XDG Home Services
- River Wayland compositor

None changes the architecture this comparison relies on. Master's `NEWS` opens a "Changes in 1.6.0" section: GNOME 48, Python 3.12 with every Python package on `pyproject-build-system`, TeX Live 2026.1, a Fossil service and a `(guix fossil-download)` module.

**Method.**
- Four reviewers each covered a group of areas.
- Each reviewer read both trees and checked every citation by reading the cited line.
- The most consequential claims were re-checked by hand before ranking, notably the root-run services, the world-readable secrets, the daemon's build identity, generation deletion, shutdown and `pull`.
- The detailed findings, with per-feature tables, are in four companion files:
  - [store, derivations and GC](guix-comparison/store-derivations-gc.md);
  - [bootstrap, packages, importers and architectures](guix-comparison/bootstrap-packages-import-arch.md);
  - [grafts, substitutes, channels and profiles](guix-comparison/grafts-substitutes-channels-profiles.md);
  - [operating-system, deploy, tests and documentation](guix-comparison/os-deploy-tests-docs.md).

Rough scale:

| | Guix | ruix |
|---|---|---|
| Package definitions | 33,729 `define-public` forms in `gnu/packages` | about 58 base names, about 25 user-facing |
| Service types | about 360 `*-service-type` definitions | none |
| Build systems | 50 | shell-script templates |
| Importers | 31 modules | crates only |
| System tests | 174 in 50 files | 5 QEMU gates |
| CLI scripts | 41 | about 40 subcommands |

## Summary by area

Status is one of `present`, `partial`, `different by design` or `missing`. It describes the area as a whole; each detail file has a per-feature table.

| Area | Status | ruix is ahead on | Main gaps | Detail |
|---|---|---|---|---|
| Store and daemon | partial | Clients cannot inject unverified objects or choose substitute servers; a reused output is re-hashed against its recorded content hash (not rebuilt) | Daemon builds as host root; whole-store lock and single-request daemon; no temp roots; no repair; no offload | [A §1](guix-comparison/store-derivations-gc.md#1-the-store-and-the-daemon) |
| Derivations and build isolation | partial (sandbox present) | No recipe code runs with network: sources are fetched by the ruix process itself, by SHA-256 (Guix's `builtin:download` also runs outside the chroot, `GUIX/nix/libstore/build.cc:2562`–`2567`, but recipe-defined fixed-output derivations such as `git-fetch` run package code with network); ELF audit before execution; strict reference scan; no unsandboxed fallback | No timeouts; network fixed-output builds share the host network; no stored logs; no `--check`/`--rounds`; no directory or Git fixed outputs | [A §2](guix-comparison/store-derivations-gc.md#2-derivations-and-build-isolation) |
| Bootstrap and trust root | present (x86 only) | No interpreter binary seed (Guix still trusts Guile 2.0.9 and static bash, tar, xz); `ruix seeds`; checks against live-bootstrap's checksums | `challenge`/`--check`; non-x86 bootstrap; R4 reproduction compared by hand | [B §1](guix-comparison/bootstrap-packages-import-arch.md#1-bootstrap-and-trust-root) |
| Packages, build systems, coverage | partial / missing at scale | Package definitions are pure data (static IR) | No check phase (no test suites run); no metadata, search or show; no propagated inputs or search paths; no transformations; about 25 user-facing packages | [B §2](guix-comparison/bootstrap-packages-import-arch.md#2-package-definitions-build-systems-and-package-coverage) |
| Grafts | partial | Grafts recorded in `system describe` | No `replacement` field; grafts do not spread to dependants; no warning when a vulnerable original remains | [C §1](guix-comparison/grafts-substitutes-channels-profiles.md#1-grafts) |
| Substitutes, `challenge`, `weather` | present (core); `challenge` missing, `weather` partial | Signatures bind the derivation | No narinfo cache or mirror fallback; zstd only; no publish server or LAN discovery | [C §2](guix-comparison/grafts-substitutes-channels-profiles.md#2-substitutes-challenge-weather) |
| Channels and authentication | present (core) | SSH signatures with no keyring branch; data-only channel files | `pull` does not update ruix; `time-machine` uses the current binary; no news or declared dependencies | [C §3](guix-comparison/grafts-substitutes-channels-profiles.md#3-channels-and-authentication) |
| Profiles, `home`, `shell`, `pack`, containers | partial | Reproducible tarball and OCI packs; unprivileged per-user stores | No search paths or hooks; profiles are not store objects; no `home`, system containers, relocatable or compressed packs; no `--pure`/`-D` | [C §4](guix-comparison/grafts-substitutes-channels-profiles.md#4-profiles-home-shell-pack-containers) |
| `operating-system` and services | partial | Rust PID 1 with dependency-ordered start, respawn with backoff, process-group cleanup | **Services run as root; static-file secrets are world-readable**; no networking, groups, LUKS, swap or UEFI; no service types or extensions; activation actions ignored; no log rotation, timers or readiness; shutdown neither unmounts nor reboots | [D §1](guix-comparison/os-deploy-tests-docs.md#1-operating-system-system-definition-bootloaders-file-systems-accounts-networking-service-composition-shepherd-vs-ruix-init) |
| Reconfigure, deploy, installers | partial | Live switch restarts only changed services and rolls back on failure | System generations cannot be deleted (boot partition never pruned); no one-step reconfigure from a config; no downgrade check; deploy has no sanity checks or multi-host file; no `vm`/`container` or ISO/qcow2/UEFI images | [D §2](guix-comparison/os-deploy-tests-docs.md#2-system-reconfigure-deploy-and-installers) |
| System tests | partial | Gates check bit-reproducibility and live upgrades end to end | 5 scenarios against 174; no harness or registry; not in CI | [D §3](guix-comparison/os-deploy-tests-docs.md#3-system-tests) |
| GC and store tooling | partial | GC is crash-safe and verifies the live set | Seeds never collected; no `--free-space`/`--delete`; no referrers, `size`, `graph`, dedup or `processes`; `system describe` lacks channel commits | [A §3](guix-comparison/store-derivations-gc.md#3-gc-and-store-tooling) |
| Importers, updaters, lint, CVE | partial | OSV CVE checks for Rust crates (Guix's CVE checker reads NVD/CPE only) | No automated CVE matching for C and system packages; `refresh` covers crates only and does not rewrite recipes; one importer | [B §3](guix-comparison/bootstrap-packages-import-arch.md#3-importers-updaters-lint-and-cve-checks) |
| Architectures and cross-building | missing (x86_64 only by design so far) | | No `--system`/`--target`; platform fixed at compile time; the bootstrap needs IA32 emulation in the host kernel | [B §4](guix-comparison/bootstrap-packages-import-arch.md#4-architectures-and-cross-building) |
| Documentation | missing for users | Detailed, dated phase records and gate logs | No manual, install guide, Steel forms reference or per-command `--help`; `README.md` and `docs/phase4-runtime.md` out of date | [D §4](guix-comparison/os-deploy-tests-docs.md#4-documentation) |

## Where ruix's choices help and hurt

**Help.**
- *Static IR.* Recipes cannot run code at build time, channel files are data, and `ruix eval` yields the whole derivation graph, so `graph`, `--check` and graft propagation can be computed without a daemon.
- *Orchestrator fetching.* Ordinary builds never see a network.
- *The Rust daemon and PID 1.* They hold the child processes, so timeouts, dropping to a service user and log handling are each a few lines.
- *Bootstrap.* The per-step source bootstrap gives a smaller trust root than Guix's, and `ruix seeds` reports it.

**Hurt.**
- *Static musl linking.* A library CVE needs every dependant rebuilt; a graft cannot rewrite a statically linked copy.
- *The whole-store lock.* Its recovery model (delete every unregistered object on open) rules out concurrency until it is redesigned.
- *No composition layer.* The service manifest is flat JSON with no service types or extensions, so there is nowhere for a service library to plug in.
- *Platform fixed at compile time.* Combined with the i386 bootstrap, this makes other architectures a large project.

## Ranked shortfalls

Effort: **S** days, **M** one to three weeks, **L** more than a month.

### 1. Security and correctness

| # | Shortfall | Effort | Design effect | Proposed follow-up |
|---|---|---|---|---|
| 1 | **Secrets in static files are world-readable and stored in the store.** Static-file contents are embedded in the generation's `manifest.json` (store mode 0444, `RUIX/crates/store/src/lib.rs:394`–`399`) and written 0644 to `/etc/ruix/system.json` and to the file itself (`RUIX/crates/cli/src/image.rs:651`–`662`). The homelab gate comment (`RUIX/bootstrap/test-qemu-homelab.sh:101`) and the private homelab channel's README both say the API token stays out of the store; it does not. Guix keeps secrets out of the store by referring to files by path (`GUIX/doc/guix.texi:39345`). | S (interim), M (secret files) | Hurts: the manifest-as-data design inlines contents. Helps: Rust activation can enforce owner and mode. | Interim: a per-file mode and owner in `static_files`, defaulting to 0600 for anything under a `secret` key, with `system.json` 0600 and the docs corrected. Then out-of-store secret files: the manifest names a path and the expected owner; `ruix deploy` sends the secret separately over SSH and never through the store. |
| 2 | **Every service runs as root.** The supervisor ignores `ServiceSpec.user`/`group` (`RUIX/crates/supervisor/src/lib.rs:228`–`262`); the Steel lowering hard-codes `root` and `restart_limit 0` (`RUIX/crates/evaluator/src/lib.rs:854`–`856`). Guix services run as their own accounts (`#:user`). | S | Helps: `setgroups`/`setgid`/`setuid` in the existing `pre_exec`. | Drop privileges in `CommandSpawner`. Pass `user`, `group` and `restart` through the Steel form. Run cyhm as its own account in the homelab gate, and fail the gate if it runs as uid 0. |
| 3 | **Daemon builds run as host root, and network fixed-output builds share the host network, loopback included** (`RUIX/crates/cli/src/daemon.rs:23`–`24`; `RUIX/docs/contracts.md:177`–`178`). Guix uses build users or an unprivileged daemon, and slirp4netns (`GUIX/nix/libstore/build.cc:2745`–`2766`). | M | Helps: the builder already runs unprivileged (Phase 10). | Run the daemon as a dedicated store-owner account. Refuse `network` derivations from daemon clients (IR v5 recipes do not need them). Copy fixed outputs to a fresh inode before hashing (the CVE-2024-27297 class). |
| 4 | **The daemon races GC and has no timeouts.** A profile install sends `build` and then `add-root` as separate requests, and `ruix gc` may run between them (`RUIX/crates/cli/src/profile.rs:471`–`487`; `daemon.rs:132`–`136`). One hung build holds the global mutex and the store lock indefinitely. | S | Helps: a single Rust process owns the child. | Register roots atomically with `build`. Add `--max-silent-time`/`--timeout` to `ruix build` and the daemon. |
| 5 | **Grafts do not spread, and nothing warns about vulnerable originals.** Each dependant needs a hand-written graft, and the configuration must name the graft (`RUIX/crates/store/src/build.rs:978`–`1087` against `GUIX/guix/grafts.scm:241`–`312`). | M | Static IR helps (an IR pass can add grafts); static linking hurts (grafts cannot fix linked-in code). | A `replacement` field on packages and an evaluator pass that grafts dependants, plus `--no-grafts`. `ruix lint` warns when a closure still contains a replaced original. |
| 6 | **No automated CVE matching for C and system packages.** The 2026-12-09 security update was found by hand (`RUIX/docs/security-updates.md`); `ruix lint --cve` covers crates through OSV. | M | Neutral | Record a CPE-style vendor and product and a version per system package, and query OSV/NVD from `ruix lint --cve`. Record patched CVE IDs from the vendored patch files, as Guix does. |
| 7 | **No `ruix challenge` or `ruix build --check`.** Reproducibility is only checked by CI and gate scripts. | S–M | Helps: canonical content hashes and the split between staging and registration. | `build --check` rebuilds into staging and compares hashes; `challenge` compares local hashes with substitute info documents. |
| 8 | **No repair, and a corrupt live object makes `ruix gc` fail** (`RUIX/crates/store/src/gc.rs:240`). | M | Helps: content hashes are canonical. | `ruix store verify [--repair]`: re-substitute or rebuild into staging and swap. |
| 9 | **Shutdown neither unmounts nor remounts `/` read-only, and there is no reboot** (`RUIX/crates/supervisor/src/bin/ruix-init.rs:90`–`105`, `sync` then power-off). | S | Neutral | Stop services in reverse dependency order, remount read-only, unmount, then power off or reboot (`ruix ctl reboot`). |
| 10 | **Manifest `activation` actions never run on real machines.** `ruix-activator` is not used by any other crate. | S–M | Neutral | Either wire the activator into `system switch` and `ruix-init`, or remove the field so a configuration cannot silently rely on it. |
| 11 | **Builds run no test suites.** No step has a check phase (Guix: `GUIX/guix/build/gnu-build-system.scm:944`). | M | Neutral | Add a `check` step to the shared build templates, on by default, with a per-package opt-out recording the reason. |
| 12 | **`pull` does not update ruix itself, and `time-machine` runs the current binary** (`RUIX/docs/channels.md:94`–`98`). Store and substitute-checking fixes only reach users through a separate binary update. | M–L | Helps: R5 already builds ruix from its own channel. | `ruix pull` builds `scheme/chains/r5.scm`'s ruix (from substitutes) and switches a `ruix` profile; `time-machine` runs the binary of that pull generation. |

### 2. Features users rely on

| # | Shortfall | Effort | Proposed follow-up |
|---|---|---|---|
| 13 | System generations cannot be deleted, so the 64 MiB boot partition is never pruned and fills; seeds are never collected. | S | `ruix system delete-generations` (refusing the current and booted ones), boot-file pruning, seed collection. |
| 14 | No network configuration: the initramfs hard-codes QEMU's `10.0.2.15/24` (`RUIX/crates/cli/src/image.rs:395`–`397`). Real hardware cannot be configured. | S–M | Static-address and DHCP fields in the system definition, applied by `ruix-init` (BusyBox `udhcpc` is already in the profile). |
| 15 | No user documentation: no manual, install guide, Steel forms reference or per-command `--help`. | M | The mdBook manual planned in the roadmap, with `--help` text generated from the same source. |
| 16 | The Steel system path is not usable as is (it forces root and `restart_limit 0`); every gate writes its system as JSON. There is no service composition or library. | M–L | A Steel `operating-system` form used by the gates, then service types with extensions (accounts, `/etc` files, supervisor entries) for sshd, cyhm, NTP and DHCP. |
| 17 | No search paths or propagated inputs, and profiles are not store objects: only `PATH` is set. | M | Search-path declarations on packages, an `etc/profile`, and profiles built as derivations (which also makes them packable). |
| 18 | Whole-store exclusive lock and single-request daemon: one user's build blocks everyone. | L (S for read-only `closure` and releasing the mutex during builds) | Per-output locks and recovery scoped to dead builders. |
| 19 | Persistent build logs, `--keep-failed` (failures only) and `--keep-going` are missing. | S | Per-derivation compressed logs and `ruix build --log-file`. |
| 20 | QEMU gates do not run in CI, and there is no shared harness. | S–M | A nightly or on-demand workflow running the five gates with TCG from the substitutes; a small shared library of gate functions. |
| 21 | Deploy has no sanity checks, rollback flag, multi-machine file or downgrade check, and `system describe` lacks channel commits. | S–M | Record the pull lock in the generation's provenance; refuse to switch to an older channel commit without `--allow-downgrades`; add `deploy --roll-back`. |
| 22 | Service operations: no log rotation, timers, readiness or socket activation; no `restart` on the control socket. | M | Size-based log rotation in the supervisor, a `restart` command, readiness through a notify file or socket, and timers as supervised one-shot services. |
| 23 | Disks and boot: UEFI, LUKS, swap, more than one file system, fsck. | L | UEFI with systemd-boot or GRUB, then LUKS through `cryptsetup` in the initramfs. |
| 24 | Packages: about 25 user-facing packages, with no metadata (licence, synopsis, home page), `search` or `show`. | L (ongoing) | Metadata fields, `ruix search`, and a package-addition rate driven by the homelab's needs. |
| 25 | x86_64 only, with no `--target`; homelabs often run aarch64. | L | A runtime platform record, cross-built aarch64 musl toolchains from the x86_64 ones, and a later native AArch64 bootstrap. |
| 26 | Directory and Git fixed outputs: sources must be tarballs. | M | `sha256-tree` fixed outputs (`ruix-tree-v1`) and a Git source kind in the orchestrator. |
| 27 | `ruix refresh` covers crates only and never rewrites recipes; upstream signatures are checked by hand. | M | GNU and GitHub-release updaters that rewrite the recipe's version and hash and verify the upstream signature. |

### 3. Conveniences

These are each recorded with references in the detail files:
- **Profiles, shell and pack:**
  - `ruix home`, `system vm` and `system container`;
  - relocatable, compressed, squashfs or deb packs;
  - `shell --pure`, `-D` and `--share`;
  - collision handling.
- **Channels:** channel news, declared dependencies, deletion of pull generations, and `describe --format json`.
- **Substitutes:** narinfo caching, mirror fallback, multiple compressions, a publish server and LAN discovery.
- **Store tooling:** deduplication (measure first), referrers, `size`, `graph`, `processes`, `copy`, `--free-space`, and offloading (CI plus substitutes already covers most of it).
- **Lint:** checkers for derivations, patch files and source archival.
- **Documentation:** internationalisation.

## Proposed follow-up work

For review; nothing is scheduled. Suggested grouping:

1. **Security hardening.** Shortfalls 1, 2, 3, 4 and 9, with the daemon's fixed-output inode copy. All are small or medium, and each can extend an existing QEMU gate with a negative check:
   - a secret not readable by another user;
   - a service not running as uid 0;
   - a build not running as host root;
   - a GC during an install.
2. **Security maintenance.** Shortfalls 5, 6, 7, 11 and 12: graft propagation, CVE matching for system packages, `challenge`/`--check`, check phases, and self-updating `pull`.
3. **Real-machine readiness.** Shortfalls 13, 14, 16, 21 and 22, plus 10 and 8: networking, generation deletion, a Steel `operating-system` with service types, deploy safety, log rotation, activation and repair.
4. **Users and breadth.** Shortfalls 15, 17, 19, 20, 24 and 27: manual and `--help`, search paths, logs, system tests in CI, package metadata and more packages, and updaters.
5. **Later.** Shortfalls 18, 23, 25 and 26 and the conveniences: concurrency, UEFI/LUKS, aarch64, Git sources.

Smaller corrections made with this report:
- `ruix system receive` now counts paths that arrive as another path's references (commit 3c57092), which explains the security update's "received 1 store path(s)".
- `docs/profiles.md` no longer lists generation deletion and the shared store as missing.

## Maintainer review (in progress)

2026-12-10:
- **Architectures** (shortfall 25): x86_64 only for now. ARM may come later, at low priority.
- **User documentation** (shortfall 15): a priority, but only once the project is more established.
- **Security comes first.** Run as many CVE checks as possible, and make grafts reach dependants.
- **Real machines:**
  - System generations need garbage collection.
  - Networking is declared in the system configuration as services, with the packages they need.
  - Shutdown, reboot and suspend belong to `ruix-init`.
- **Services:** the aim is the services the maintainer uses, not Guix's whole library.

## Gate

The Phase 13 gate (`docs/roadmap-after-phase7.md`) asks for three things:
- **The pinned Guix commit and archive hash:** done, see Provenance.
- **A status per area with references on both sides:** done, see the summary table and detail files.
- **A review of the ranked shortfalls and follow-up proposals with the maintainer before any is scheduled:** pending.

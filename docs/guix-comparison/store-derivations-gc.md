# Findings A: store and daemon, derivations and build isolation, GC and store tooling

`GUIX/` is Guix master at commit 173a766c468d5e992c000f202337cadd1674815a (2026-12-10); `RUIX/` is this repository at commit 824d3d1. Citations are `path:line` and were checked by reading the line. See [the summary](../guix-comparison.md) for provenance and the ranked shortfalls.

---

## 1. The store and the daemon

### Guix

- **Store database.** The store database is SQLite, with a `ValidPaths` table (path, NAR hash, registration time, deriver, NAR size), a `Refs` table that indexes references in both directions, and a `DerivationOutputs` table (GUIX/nix/libstore/local-store.cc:266-294). It sets a one-hour busy timeout (local-store.cc:217), a configurable `synchronous` mode (local-store.cc:230-231) and WAL or truncate journalling (local-store.cc:236-246).
- **Locking.** Guix has no single store lock. Concurrent builders take a lock on each output path (GUIX/nix/libstore/build.cc:1208) and are limited by `maxBuildJobs` (build.cc:1278). GC takes a global GC lock (GUIX/nix/libstore/gc.cc:30-50). Running clients register *temporary roots* (gc.cc:146; build.cc:813, 927, 935), so GC never deletes something that a client is still using.
- **Daemon.** It forks one process per connection (GUIX/nix/nix-daemon/nix-daemon.cc:1033-1060) and gets the client's uid from `SO_PEERCRED` (nix-daemon.cc:991-994). Its RPC surface is broad: validity, references and referrers, deriver queries, add-to-store, build-paths with a build mode, temp and indirect roots, find-roots, collect-garbage, import/export, optimise and verify (GUIX/nix/libstore/worker-protocol.hh:15-48).
- **Trust rules in the daemon.** Repair is privileged ("repairing is a privileged operation", nix-daemon.cc:512-515). An imported archive always needs a signature, even from trusted users (nix-daemon.cc:494-496).
- **Build users.**
  - When run as root, the daemon takes a uid from the `--build-users-group` pool (GUIX/nix/nix-daemon/guix-daemon.cc:107) and locks it per build (build.cc:476-525).
  - Guix can also run the daemon *as an unprivileged user* on unprivileged user namespaces. The manual calls this "the second and preferred option" (GUIX/doc/guix.texi:1093-1101). In that mode a fresh user namespace is added when there is no build user (build.cc:2766-2767).
- **Daemon options** (guix-daemon.cc:92-161):
  - build limits: `--cores`, `--max-jobs`, `--timeout`, `--max-silent-time`, `--rounds`;
  - sandbox: `--disable-chroot`, `--chroot-directory`, `--isolate-host-loopback`, `--allow-aslr`;
  - substitutes and offload: `--substitute-urls`, `--no-substitutes`, `--discover`, `--no-offload`;
  - logs and failures: `--cache-failures`, `--lose-logs`, `--log-compression`;
  - store and GC: `--disable-deduplication`, `--gc-keep-outputs`, `--gc-keep-derivations`;
  - connection: `--listen`.
- **Offloading.** `guix offload` is the daemon's build hook. It reads `/etc/guix/machines.scm` and sends missing inputs over SSH (GUIX/guix/scripts/offload.scm:24-26, 91-115, 150). It picks a machine by load (offload.scm:486), runs `parallel-builds` jobs per machine (offload.scm:115) and has `test` and `status` subcommands (offload.scm:840, 852). The daemon passes its timeouts to the hook (build.cc:1556-1562).
- **Verification and repair.**
  - `verifyStore` checks that every valid path exists and, optionally, re-hashes its contents. A modified path is *repaired* by re-substituting it (local-store.cc:1477-1519; `repairPath` at build.cc:4505).
  - Exposed as `guix gc --verify[=repair,contents]` (GUIX/guix/scripts/gc.scm:187) and `guix build --repair` (GUIX/guix/scripts/build.scm:517). Repair mode rebuilds or re-substitutes a corrupt closure (build.cc:998-1082).

### ruix

- **Store layout.** A store is a directory holding `store/`, `staging/`, `metadata.sqlite`, a `lock` file and a version marker (RUIX/crates/store/src/lib.rs:78-107). Logical paths are always `/ruix/store/...` (lib.rs:195-200).
- **Schema** (lib.rs:67-73):
  - `seeds` and `seed_origins`;
  - `outputs(derivation, name, path, hash, refs)`, where references are a JSON text column;
  - `generations`;
  - `grafts`.

  There is no reverse-reference index and no size column, and derivations themselves are not stored. The derivation ID is recorded, but the derivation JSON is not.
- **Locking.** `Store::open` takes an **exclusive `flock` on the whole store** (lib.rs:76-87). Imports, builds and GC are therefore fully serialized, one process at a time. `open_read_only` takes no lock and opens SQLite read-only (lib.rs:129-165). No pragmas are set on the writable connection; only foreign keys (lib.rs:105-106).
- **Crash safety.**
  - Outputs are normalized, fsynced and renamed into `store/`, then registered in one SQLite transaction (RUIX/crates/store/src/build.rs:547-593).
  - On open, `recover()` deletes every unregistered object and all staging, and drops generation roots whose rows did not commit (build.rs:29-72).
  - This works because the exclusive lock guarantees no other writer.
- **Continuous verification.** Every reuse of a registered output re-hashes it against its recorded content hash (`registered_outputs`, build.rs:525-541). So does every closure walk (`closure`, build.rs:117-168), which GC, `ruix root add`, `ruix deploy` and `ruix system describe` all use. Corruption is detected eagerly, but it is only reported as an error ("registered output … is corrupt", build.rs:532-536, 154-158).
- **Daemon.** `ruix daemon` (RUIX/crates/cli/src/daemon.rs) runs as root.
  - It is a Unix socket with mode 0666 (daemon.rs:257-260). Each connection carries one JSON request, and the user is identified by `SO_PEERCRED` (daemon.rs:84-108).
  - There are five ops: `build`, `add-root`, `remove-root`, `info` and `profile-dir` (daemon.rs:144-196).
  - Clients cannot choose substitute servers or keys. Only root's `/etc/ruix/substitutes` is used (daemon.rs:235-248; RUIX/docs/live-systems.md:136-142).
  - A thread per connection exists, but every request takes one global `Mutex` (daemon.rs:211) and re-opens (and so `flock`s) the store per request (daemon.rs:132-136). **Only one request runs at a time, machine-wide.**
  - A `build` reply carries only built, substituted and reused counts (daemon.rs:158-162). Build output goes to the daemon's own stderr, not to the client.
  - Builds run "as root inside its user namespace". Build accounts are listed as not yet done (daemon.rs:23-24; live-systems.md:165-169).
- **Per-user unprivileged stores.** These are real: without a daemon, profile commands open `<state>/store` as the user (RUIX/crates/cli/src/profile.rs:412-434).
- **`ruix store missing`.** Reads paths from stdin and prints those that are neither registered nor substitutable (RUIX/crates/cli/src/system.rs:327-354). It is the only `ruix store` subcommand (RUIX/crates/cli/src/main.rs:596).
- **Offloading.** There is none. Heavy builds are moved to GitHub CI, which publishes signed substitutes (AGENTS.md; `ruix publish`, main.rs:874-900).
- **Repair.** There is none. Nothing re-substitutes or rebuilds a corrupt path. Because a live corrupt object makes `closure()` fail, it also makes GC fail (RUIX/crates/store/src/gc.rs:240).

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Store database with references | local-store.cc:266-294 | lib.rs:67-73 | partial | Forward references only, as JSON; no referrer index, deriver document or size |
| Concurrent builds and clients | build.cc:1208, 1278; nix-daemon.cc:1033 | lib.rs:76-87; daemon.rs:211 | missing | Whole-store exclusive lock plus a global daemon mutex |
| Temporary GC roots for in-flight clients | gc.cc:146; build.cc:813 | none | missing | See the daemon race below |
| Daemon with peer-credential auth | nix-daemon.cc:991 | daemon.rs:84-108 | present | Small, JSON, five ops |
| Client cannot inject unverified store objects | nix-daemon.cc:494-496 | daemon.rs:9-15 | present | Stricter than Guix: clients cannot pick substitute URLs |
| Build users / unprivileged daemon | build.cc:476-525; guix.texi:1093-1101 | daemon.rs:23-24 | missing | Daemon builds as host root inside a user namespace |
| Build logs returned to client | build.cc:3418 (log files) | daemon.rs:158-162 | missing | |
| Offload to other machines | offload.scm:24-26 | none | missing | CI and substitutes instead (different by design, in part) |
| Verify store | local-store.cc:1477; gc.scm:187 | build.rs:117-168, 525-541 | different by design | Verified on every use, not as a separate pass; no whole-store command |
| Repair (`--verify=repair`, `build --repair`) | local-store.cc:1519; build.scm:517 | none | missing | |
| `--disable-chroot` | guix-daemon.cc:103 | contracts.md:115 | different by design | ruix has no unsandboxed fallback |
| TCP `--listen` / `--discover` | guix-daemon.cc:155, 129 | none | missing | `ruix deploy` uses SSH instead |

### Shortfalls

1. **Daemon builds run as host root. There are no build users and no unprivileged-daemon mode.**
   - Severity: security/correctness.
   - Effort: M.
   - Evidence: daemon.rs:23-24, live-systems.md:165-169. Bubblewrap maps "the invoking user" to uid 0 (RUIX/docs/contracts.md:120-121). Under the daemon the invoking user is real root, and only `--cap-drop ALL` (RUIX/crates/builder/src/lib.rs:136-137) and the namespaces stand between a build and host root. Any local user can submit a plan (daemon.rs:145-157).
   - Design effect: this *helps*, because the builder already works unprivileged (Phase 10). The daemon could simply run as a dedicated `ruix-daemon` account, which is Guix's preferred mode (guix.texi:1093-1101), or `setuid` to a pool uid before calling bwrap.
   - Follow-up: run the daemon as a non-root store owner, with root only for `profile-dir` chown (or pre-created dirs). Add a QEMU gate asserting build processes' host uid is not 0.

2. **Whole-store exclusive lock and a global daemon mutex. There are no concurrent builds or clients, and no `--max-jobs`.**
   - Severity: user-facing feature.
   - Effort: L.
   - Evidence: lib.rs:76-87, daemon.rs:211, build.rs:307-344 (sequential recursive build). One user's multi-hour build blocks every other user's install and root's `ruix gc`, `ruix closure` (which opens the store writable, main.rs:825) and `system switch`.
   - Design effect: it hurts. `recover()` deleting every unregistered object (build.rs:37-44) *depends* on there being no concurrent writer, so per-path locks need a different recovery scheme, such as per-build staging ownership and temp roots.
   - Follow-up:
     - Short term (S): open read-only where possible (`closure`) and release the daemon mutex during builds.
     - Long term: per-output locks, a worker pool and recovery scoped to dead builders.

3. **GC can race a daemon client between build and root registration.**
   - Severity: security/correctness (data loss, not a privilege issue).
   - Effort: S.
   - Evidence: a profile install sends `build` and then, in a separate request, `add-root` (profile.rs:471-474, 485-487). The daemon re-opens the store per request precisely "so root's own commands (`ruix gc`) can run between requests" (daemon.rs:132-136; live-systems.md:149-150). A GC in that window collects the just-built outputs. Guix prevents this with temp roots (gc.cc:146).
   - Follow-up: make `build` take the roots to register atomically, or add per-connection temp roots that GC honours.

4. **No repair, and corruption blocks GC.**
   - Severity: security/correctness.
   - Effort: M.
   - Evidence: detection is good (build.rs:525-541), but a corrupt live object makes `closure()` and therefore `gc` error out (gc.rs:240, build.rs:154-158). There is no `ruix store verify` / `repair` and no `build --repair`.
   - Design effect: it helps. Content hashes are already canonical (`ruix-tree-v1`, build.rs:737-744) and the substitute path verifies signatures, so a repair can re-substitute or rebuild into staging and atomically replace.
   - Follow-up: `ruix store verify [--repair]`, which re-substitutes or rebuilds corrupt paths under the lock.

5. **No build logs for daemon clients, and no persistent logs at all.**
   - Severity: user-facing feature.
   - Effort: S.
   - Evidence: daemon.rs:158-162; see Area 2, shortfall 3.
   - Follow-up: write per-derivation logs under the store (like `drvs/`, build.cc:3418), stream them to the client and add `ruix build --log-file`.

6. **No offloading.**
   - Severity: convenience.
   - Effort: L.
   - Design effect: x86_64-only and the CI-plus-substitutes model reduce the need. `ruix deploy` already speaks SSH and `store missing` (system.rs:433-581), so the transport exists.
   - Follow-up: defer. Document CI-as-builder as the supported pattern.

---

## 2. Derivations and build isolation

### Guix

- **Derivations.**
  - A derivation is a store file (`.drv`): outputs, inputs, sources, system, builder, args, env and file name (GUIX/guix/derivations.scm:137-148).
  - Each output carries a hash algorithm, hash and `recursive?` flag (derivations.scm:150-155). Fixed-output derivations can be flat or recursive (NAR), as used by `git-fetch` (GUIX/guix/git-download.scm:212, 258). `url-fetch` variants are at GUIX/guix/download.scm:483-581.
  - Fixed-output paths depend only on name and hash (`fixed-output-path`, derivations.scm:852).
  - The `derivation` procedure also supports `allowed-references`/`disallowed-references`, `leaked-env-vars`, `local-build?` and `substitutable?` (derivations.scm:798-812). The daemon enforces the reference limits (build.cc:3342-3345).
- **Chroot and namespaces.**
  - The build root is a chroot in a new mount, network, PID, IPC and UTS namespace (build.cc:2760), with hostname `localhost` (build.cc:2770).
  - `/dev` gets a fixed device set, plus `/dev/kvm` when present (build.cc:2894-2910).
  - The daemon disables ASLR via `personality` unless `--allow-aslr` (build.cc:2537; guix-daemon.cc:161).
- **Network for fixed-output builds.** These get network through `slirp4netns` in their own namespace (build.cc:2745-2756), not the host namespace. The host loopback can be cut with `--isolate-host-loopback` (guix-daemon.cc:159; build.cc:2763-2764). After the build, a fixed output is copied afresh so that no leaked file descriptor can alter it (CVE-2024-27297, build.cc:1450-1464).
- **Limits.**
  - Timeouts: `--max-silent-time` and `--timeout` are enforced by the worker loop (build.cc:4414-4434), and both are options of `guix build` (build.scm:308, 314).
  - Cores and jobs: `--cores` sets `NIX_BUILD_CORES` (build.cc:2594; build.scm:326). `--max-jobs` bounds parallel derivations (build.cc:1278; build.scm:333).
  - Logs: `maxLogSize` caps logs (build.cc:3603).
- **Reproducibility checks.**
  - `--check` rebuilds and compares with the existing output ("may not be deterministic", build.cc:3282-3296; build.scm:511).
  - `--rounds=N` builds N times (build.cc:1146; build.scm:267).
  - `guix challenge` compares local results with substitute servers (GUIX/guix/scripts/challenge.scm:472-503).
- **Debugging.**
  - `--keep-failed` keeps the build directory (build.cc:3522-3526; build.scm:257).
  - `--keep-going` continues past failures (build.scm:262).
  - Logs are stored per derivation (build.cc:3418) and retrievable with `--log-file` (build.scm:558).
- **Reference scanning** looks for the hashes of the inputs' closure and the outputs (`allPaths`, build.cc:629, 1110, 1137, 3282).
- **RUNPATH validation** is a build-side phase (`validate-runpath`, GUIX/guix/build/gnu-build-system.scm:570), not a daemon audit.

### ruix

- **IR.**
  - A derivation is JSON: `network`, `name`, `system`, `builder`, `args`, `env`, `inputs`, `outputs`, `mounts` and `phases` (RUIX/crates/common/src/lib.rs:43-64).
  - Outputs are `Ordinary` or `Fixed { sha256 }` (common lib.rs:203-206).
  - Identity is a domain-separated hash of the whole derivation (v1–v5 domains, common lib.rs:632-645). An output path is the hash of (derivation ID, output name) (common lib.rs:646-659).
  - IR v5 sources are *seeds* whose path depends only on name and SHA-256 (common lib.rs:1031-1039; RUIX/docs/ir-v5.md:35-37). `ruix build` fetches them in the orchestrator, "Build sandboxes never get network access for this" (ir-v5.md:38-40; build.rs:199-225, 263-305).
- **Fixed outputs** are checked with a flat SHA-256 of a *regular file* (build.rs:495-503; `hash_file` rejects non-files at lib.rs:602-607). There is no recursive or directory fixed hash. `SeedTree` inputs cannot be executed: "seed tree execution is not implemented" (build.rs:387-391). Sources are HTTP(S) URL lists only (`SourceSpec`, common lib.rs:31-36).
- **Sandbox.** Bubblewrap is configured as follows:
  - Namespaces and identity: new user, PID, UTS, IPC and cgroup namespaces, uid/gid 0, hostname `ruix-build`, `--die-with-parent`, `--new-session`, `--cap-drop ALL`.
  - Filesystem: `--clearenv`, a minimal `--dev /dev`, a private `/proc`.
  - Environment: `SOURCE_DATE_EPOCH=1` and `RUIX_BUILD_CORES` (builder lib.rs:119-153).
  - The network is unshared unless `derivation.network` is set (builder lib.rs:567-569). Phase derivations always unshare it (builder lib.rs:781).
  - Inputs are read-only binds at their logical paths (builder lib.rs:570-572). Host "runtime mounts" are limited to a fixed destination allow-list (`/lib/ld-musl-x86_64.so.1`, `/bin/sh`, `/etc/resolv.conf`, …), with containment and type checks (builder lib.rs:57-103).
  - There is no unsandboxed fallback (RUIX/docs/contracts.md:115-116).
- **Network fixed-output builds** (IR v3) must have exactly one fixed output (builder lib.rs:520-530; common lib.rs:761-769). However, "the builder shares the host network namespace and can contact local services" (contracts.md:177-178).
- **ELF audit (ruix-specific).**
  - Before running, the builder and (when there are runtime mounts) every ELF input are resolved against a symlink "view" of only the declared inputs and mounts. A missing interpreter or `DT_NEEDED` entry fails the build before entering bwrap (builder lib.rs:539-557; RUIX/crates/builder/src/audit.rs:283-292).
  - After phase builds, every ELF output is audited against the same view (build.rs:442-455, 596-720).
- **Reference scanning.** Candidates are *every registered object* in the store, not only the inputs' closure (build.rs:456-468). Bare hash parts are also matched (build.rs:866-887). An absolute `/ruix/store/<hash>-` string that names no registered object fails the build (build.rs:857-860).
- **Cores and jobs.** `RUIX_BUILD_CORES` is the host's variable or the available parallelism, and is not hashed (builder lib.rs:105-115). There is no CLI `--cores`. Builds are strictly sequential (build.rs:307-344). `ruix build` accepts only `--store`, `--bwrap`, the substitute options and `--no-substitutes` (main.rs:923-934).
- **Timeouts.** There are none. The builder waits with `.status()` (builder lib.rs:607, 831-835).
- **Logs.**
  - Phase stdout and stderr go to files inside the temporary build tree (builder lib.rs:774-777). On failure, the error carries a tail of about 20 lines plus a `config.log` tail (builder lib.rs:614-680, 836-842). The tree is then deleted unless `RUIX_KEEP_BUILD_TREE` is set (builder lib.rs:496-503).
  - Non-phase builders inherit stdout and stderr (builder lib.rs:607). Nothing is kept after the build.
- **Keep-failed.** Only the environment variable `RUIX_KEEP_BUILD_TREE` exists, and it keeps *every* tree, successful or not (builder lib.rs:496-503; build.rs:370-379).
- **Reproducibility checks.** There is no per-derivation `--check` or `--rounds`. Reproducibility is checked at chain level by `bootstrap/test-source-chain.sh` (two fresh stores, a reference store or recorded outputs; RUIX/bootstrap/test-source-chain.sh:1-27) and by the monthly `reproduce.yml` (AGENTS.md).
- **Platform.** The derivation's `system` must equal the compiled platform (build.rs:189-198). There is no `--system` and no emulation.

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Derivation as an inspectable store object | derivations.scm:137-148 | common lib.rs:43-64; not stored | partial | IR is canonical JSON (`ruix eval`), but derivations are not kept in the store |
| Namespace sandbox | build.cc:2760 | builder lib.rs:119-153 | present | Bubblewrap; comparable namespaces |
| Network off for ordinary builds | build.cc:2760 (CLONE_NEWNET) | builder lib.rs:567-569, 781 | present | |
| Source fetching outside the sandbox | (Guix uses FODs or built-in `download`) | build.rs:199-225; ir-v5.md:38-40 | different by design | Orchestrator fetch by SHA-256; stronger |
| FOD network isolation (slirp4netns, loopback) | build.cc:2745-2764; guix-daemon.cc:159 | contracts.md:177-178 | missing | v3 FODs share the host network namespace |
| FOD fd-leak hardening (CVE-2024-27297) | build.cc:1450-1464 | — | partial | Path = derivation ID limits cross-derivation poisoning (see shortfall 6) |
| Recursive / directory fixed-output hashes (git) | derivations.scm:150-155; git-download.scm:212 | build.rs:495-503; lib.rs:602-607 | missing | Flat single-file SHA-256 only |
| `--max-silent-time` / `--timeout` | build.cc:4414-4434; build.scm:308, 314 | none | missing | |
| `--cores` | build.cc:2594; build.scm:326 | builder lib.rs:105-115 | partial | Environment variable only; no CLI option |
| `--max-jobs` / parallel derivations | build.cc:1278; build.scm:333 | build.rs:307-344 | missing | |
| `--check` / `--rounds` / `challenge` | build.cc:3282-3296, 1146; challenge.scm | test-source-chain.sh:1-27 | partial | Chain-level gate scripts only |
| `--keep-failed` | build.cc:3522; build.scm:257 | builder lib.rs:496-503 | partial | Environment variable; keeps all trees |
| `--keep-going` | build.scm:262 | build.rs:342 (`?` aborts) | missing | |
| Stored build logs / `--log-file` | build.cc:3418; build.scm:558 | builder lib.rs:614-680 | missing | Error-message tails only |
| Allowed/disallowed references | build.cc:3342-3345 | none | missing | |
| ELF interpreter / NEEDED audit | gnu-build-system.scm:570 (in build) | builder lib.rs:539-557; build.rs:442-455 | different by design | ruix's is daemon-side and pre-execution; stronger |
| Strict reference scan | build.cc:3282 | build.rs:456-468, 857-860 | different by design | Unknown store hashes are an error |
| ASLR disabled for reproducibility | build.cc:2537 | none | missing | Minor |
| Multi-system builds (`--system`) | guix-daemon.cc:92 | build.rs:189-198 | different by design | x86_64-only |

### Shortfalls

1. **No build timeouts (`--max-silent-time`, `--timeout`).**
   - Severity: user-facing feature (and a denial-of-service risk under the shared daemon: a hung build holds the global mutex and store lock indefinitely, daemon.rs:211, lib.rs:87).
   - Effort: S.
   - Evidence: builder lib.rs:607, 831-835.
   - Design effect: it helps, because a single Rust process owns the child. Poll with `wait_timeout`, read the piped output and kill the bwrap process group.
   - Follow-up: add `--max-silent-time` and `--timeout` to `ruix build` and daemon configuration. Report "timed out" as distinct from failure.

2. **Network fixed-output derivations share the host network namespace, including loopback.**
   - Severity: security/correctness.
   - Effort: M.
   - Evidence: contracts.md:177-178. The daemon accepts any valid plan, including `network: true` (daemon.rs:145-157). Guix isolates these with slirp4netns and can cut the host loopback (build.cc:2745-2764).
   - Design effect: it partly helps. IR v5 recipes fetch sources in the orchestrator (ir-v5.md:38-40), so v3 network derivations could simply be refused by the daemon, or deprecated.
   - Follow-up: reject `network` derivations in daemon requests (S), or run them under `pasta` or `slirp4netns` with no host loopback.

3. **No persistent build logs; keep-failed is environment-only and indiscriminate.**
   - Severity: user-facing feature.
   - Effort: S.
   - Evidence: builder lib.rs:496-503, 614-680, 836-842. The failure message prints a log path in a tree that has already been deleted unless `RUIX_KEEP_BUILD_TREE` is set.
   - Follow-up: keep compressed per-derivation logs under the store state directory, and add `ruix build --log-file`, `--keep-failed` (failures only) and `--keep-going`.

4. **No per-derivation reproducibility check (`--check`, `--rounds`, `challenge`).**
   - Severity: user-facing feature.
   - Effort: M.
   - Evidence: only chain-level scripts exist (test-source-chain.sh:1-27).
   - Design effect: it helps. Outputs already have canonical content hashes, and the staging and registration split (build.rs:370-519) makes "build to staging and compare without registering" easy.
   - Follow-up: `ruix build --check`, which rebuilds the roots' derivations in staging and diffs content hashes. Add a `ruix challenge` against substitute info documents.

5. **No recursive (directory) fixed outputs or Git sources.**
   - Severity: user-facing feature.
   - Effort: M.
   - Evidence: `Output::Fixed` uses a flat file hash (build.rs:495-503; lib.rs:602-607), and `SeedTree` is not executable (build.rs:387-391). Upstreams that publish only Git tags need a tarball URL.
   - Design effect: `ruix-tree-v1` (build.rs:737-744) is a ready-made recursive hash, and the orchestrator-fetch design extends naturally to a Git fetcher.
   - Follow-up: add `sha256-tree` fixed outputs and an orchestrator `git` source kind.

6. **Fixed-output fd-leak hardening (CVE-2024-27297 class).**
   - Severity: security/correctness.
   - Effort: S.
   - Evidence: after a network build, ruix hashes the file (build.rs:495-503) and then normalizes and computes the content hash (build.rs:505-506) without re-copying. An fd leaked through the shared network namespace could modify it in between.
   - Design effect: it *helps* a lot. The output path is derived from the full derivation ID (common lib.rs:646-659), not only the hash, so a hostile derivation cannot poison another recipe's fixed output. The residual risk is self-inflicted.
   - Follow-up: copy fixed outputs to a fresh inode before hashing, as Guix does (build.cc:1450-1464).

7. **No `--max-jobs` or parallel derivation scheduling.**
   - Severity: convenience.
   - Effort: M, after Area 1 shortfall 2.
   - Evidence: build.rs:307-344.
   - Follow-up: a dependency-ordered worker pool, once per-output locking exists.

8. **No allowed/disallowed references.**
   - Severity: convenience.
   - Effort: S.
   - Evidence: there are no such fields (common lib.rs:43-64). The strict scan (build.rs:857-860) catches unknown hashes, but not unwanted *known* references, for example a profile accidentally retaining a bootstrap compiler.
   - Follow-up: add an IR field checked after `normalize_and_sync`. This is useful for the "no bootstrap seed in runtime closure" Phase 7 claims.

---

## 3. GC and store tooling

### Guix

- **`guix gc`** options (GUIX/guix/scripts/gc.scm:134-230):
  - collection: `-C [MIN]`, `-F/--free-space`, `-D/--delete`, `-d/--delete-generations`;
  - store maintenance: `--optimize`, `--verify`, `--vacuum-database` (root only);
  - listing: `--list-roots`, `--list-busy`, `--list-dead`, `--list-live`, `--list-failures`, `--clear-failures`;
  - graph queries: `--references`, `-R/--requisites`, `--referrers`, `--derivers`.
- **Roots.** These are found under `gcroots`, `profiles` and indirect `gcroots/auto` (gc.cc:271-332, 286-292; `addPermRoot` at gc.cc:84-98), plus temp roots (gc.cc:146, 675).
- **Free-space target.** Collection stops after `maxFreed` bytes (gc.cc:465-466, 706).
- **Keep options.** `gc-keep-outputs` and `gc-keep-derivations` retain build-time dependencies (gc.cc:510; guix-daemon.cc:147-150).
- **Deduplication.** Store files are hard-linked through `/gnu/store/.links` (optimise-store.cc:94-149, 239-252), automatically unless `--disable-deduplication` (guix-daemon.cc:134).
- **`guix size`** reports closure sizes from `nar-size`, even from substitutes (GUIX/guix/scripts/size.scm:63-68, 105, 257-273).
- **`guix graph`** has package, bag, derivation, reference, referrer and module node types and several backends (GUIX/guix/scripts/graph.scm:403-414, 472-505).
- **`guix describe`** supports the human, channels, channels-sans-intro, json and recutils formats, plus `-p PROFILE` (GUIX/guix/scripts/describe.scm:51, 62-74).
- **`guix system describe`** prints the generation's channels and configuration file (GUIX/guix/scripts/system.scm:480, 536-547). `guix system delete-generations` exists (system.scm:991, 1450).
- **`guix archive`** supports `--export [-r]`, `--import`, `--missing`, `--extract`, `--list`, `--generate-key` and `--authorize` (GUIX/guix/scripts/archive.scm:127-163).
- **`guix copy`** supports `--to` and `--from` over SSH (GUIX/guix/scripts/copy.scm:135-138). It uses `send-files` and `retrieve-files` (GUIX/guix/ssh.scm:514, 635, 658).
- **`guix processes`** lists daemon sessions, their clients, child processes and locks (GUIX/guix/scripts/processes.scm:38-41, 314-326).

### ruix

- **`ruix gc [--dry-run] [--allow-no-roots] [--store]`** (main.rs:629-658).
  - Live objects are the closure of generation roots (`gc-roots/<id>`, verified against the manifest identity and recorded references) and of named user roots (gc.rs:201-246, 266-313).
  - It refuses a rootless store (gc.rs:156-160). Dry-run works on read-only stores (gc.rs:145-147).
  - It deletes metadata rows in one transaction before files, so an interrupted GC is completed by `recover()` (gc.rs:9-11, 164-178).
  - **Only `outputs` and `generations` are ever collected. Seeds (every fetched source tarball and imported binary seed) are never collected** (gc.rs:182-199). The only `DELETE` statements are gc.rs:166-167.
  - Computing the live set re-hashes every live object (gc.rs:240 → build.rs:152-158). This is safe but costs O(store size) I/O per GC.
- **`ruix root add|remove|list`** manages named symlinks in `roots/` to any registered output, seed or generation, after verifying its closure (main.rs:659-689; gc.rs:49-136).
- **System generations cannot be removed from the CLI.** `Store::unroot_generation` (lib.rs:473) is called only from tests (lib.rs:806, 958). `ruix system` has `build`, `import`, `switch`, `describe`, `install` and `receive` (main.rs:586-596, 602, 708-711). `ruix delete-generations` handles *profile* generations only (live-systems.md:159-162).
- **`ruix closure <path>...`** prints the verified runtime closure, the equivalent of `--requisites` (main.rs:819-829; build.rs:114-168). It opens the store with the exclusive lock (main.rs:825), so it blocks behind a running build.
- **`ruix seeds [--json] <module>` / `--inventory`** reports a module's transitive *seed* closure with recorded provenance (main.rs:818). Guix has no direct counterpart (AGENTS.md).
- **`ruix system describe <gen>`** prints packages with their resolved paths, the profile, the kernel, the closure size in objects, and every graft with its replacements (system.rs:736-782). The manifest's provenance records only `package:<name> → derivation:<id>` (RUIX/crates/evaluator/src/lib.rs:713-716). **It does not record which channel commits produced the generation**, unlike Guix's `channels:` (system.scm:541).
- **`ruix describe [--format text|lock] [--generation N]`** describes pull generations (RUIX/crates/cli/src/channels.rs:185-207). It has no JSON format and no `-p PROFILE`.
- **Transfer.**
  - `Store::missing` (RUIX/crates/store/src/transfer.rs:55-63) is exposed as `ruix store missing`.
  - `add_paths` adds paths from signed substitutes (transfer.rs:68-82).
  - `copy_closure_from` copies a closure between local stores, re-hashing each output (transfer.rs:86-155), for `ruix image`.
  - `ruix deploy` asks the target what it is missing, packs those paths as signed substitutes and streams a tar to `ruix system receive` over SSH (system.rs:433-581, 358-428).
  - `ruix publish` exports signed substitutes to a directory (main.rs:874-900).
- **Not present:**
  - GC targets and deletion: `--free-space`/`-C MIN`, `--delete PATH`;
  - graph queries: `--referrers`, `--derivers`;
  - listings: `--list-dead`/`--list-live`;
  - store maintenance: `--optimize`/dedup, `--vacuum-database`;
  - tools: `size`, `graph`, `processes`, a generic `copy --from`/`--to` for arbitrary items, and `archive --import` as a standalone command (import happens through `--substitute-urls file://…` or `system receive`).

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Reachability GC with roots | gc.cc:634-767 | gc.rs:149-246 | present | Generation and named roots, crash-safe |
| Dry run / list-dead | gc.scm:202 | gc.rs:145-147; main.rs:636-640 | present | `--dry-run` prints "would collect" |
| `--list-live`, `--list-roots` | gc.scm:194, 206 | main.rs:680-686 (`root list`) | partial | Roots listed; no live list |
| Seed (source) collection | (sources are ordinary store items) | gc.rs:182-199 | missing | Seeds accumulate forever |
| `--free-space` / `-C MIN` | gc.scm:150, 162; gc.cc:465, 706 | none | missing | |
| `--delete PATH` | gc.scm:165 | none | missing | |
| Delete system generations | system.scm:991, 1450; gc.scm:169 | lib.rs:473 (test-only) | missing | Profiles only (live-systems.md:159) |
| Indirect roots (`gcroots/auto`) / `build -r` | gc.cc:84-98, 286-292 | gc.rs:49-86 | partial | Named roots in the store dir only |
| Temporary roots | gc.cc:146 | none | missing | Serialized by the lock locally; racy via the daemon |
| keep-outputs / keep-derivations | gc.cc:510; guix-daemon.cc:147-150 | none | missing | Build-time inputs are not retained unless rooted |
| `--requisites` / `--references` | gc.scm:210-214 | main.rs:819-829 | present | `closure`, with verification |
| `--referrers` | gc.scm:218 | none | missing | No reverse index (lib.rs:70) |
| `--derivers` | gc.scm:222 | `outputs.derivation` column (lib.rs:70) | partial | Only the ID; the derivation is not stored |
| `--optimize` / dedup | optimise-store.cc:94-252; gc.scm:183 | none | missing | |
| `--vacuum-database` | gc.scm:142 | none | missing | Minor |
| `--verify` | gc.scm:187 | build.rs:117-168 (implicit) | partial | Verify on use; no command |
| `guix size` | size.scm:63-122 | `system describe` object count (system.rs:780) | missing | No byte sizes recorded |
| `guix graph` | graph.scm:403-505 | `ruix seeds` (main.rs:818) | partial | Seed closure only; no graph output |
| `guix describe` | describe.scm:51-74 | channels.rs:185-207 | present | Fewer formats; no `-p` |
| `guix system describe` with channels | system.scm:536-547 | system.rs:736-782 | partial | Shows grafts; no channel commits |
| `guix archive` export/import/missing/keys | archive.scm:127-163 | main.rs:874-921; system.rs:327-354 | partial | `publish`, `substitute-key`, `store missing`; no standalone import or extract |
| `guix copy --to/--from` | copy.scm:135-138 | system.rs:433-581 | partial | `deploy` pushes generations only; no `--from` |
| `guix processes` | processes.scm:38-41 | none | missing | |

### Shortfalls

1. **Seeds are never garbage-collected, and system generations cannot be deleted.**
   - Severity: user-facing feature (disk exhaustion on long-lived homelab machines after many `system switch`/`receive` cycles and source updates).
   - Effort: S.
   - Evidence: gc.rs:182-199, lib.rs:473 (test-only callers lib.rs:806, 958).
   - Design effect: neutral. Seeds are content-addressed (common lib.rs:1031-1039), so collecting unreferenced ones is safe and they can be re-fetched.
   - Follow-up:
     - Collect unrooted seeds, with an option to keep sources for offline rebuilds.
     - Add `ruix system delete-generations [pattern]` that refuses the current and booted generations.

2. **No space-targeted or selective GC.**
   - Severity: convenience.
   - Effort: S.
   - Evidence: gc.rs:149-180; main.rs:629-658. There is no `--free-space`, `-C MIN`, `--delete PATH`, `--list-live`, or freed-bytes report.
   - Design effect: the GC re-hashes the whole live set on each run (gc.rs:240), which makes frequent automatic GC costly on large stores.
   - Follow-up: add `--free-space`, `--delete` and a size report. Consider a "trust registered hashes" fast path for GC, keeping full verification in `ruix store verify`.

3. **Missing store introspection: referrers, sizes and graphs.**
   - Severity: convenience. It is user-facing for security updates: "what depends on this vulnerable path?" needs `--referrers`.
   - Effort: M.
   - Evidence: references are a JSON column with no reverse index (lib.rs:70). There are no sizes and no stored derivations.
   - Design effect: static IR helps. `ruix eval` already yields the whole derivation graph, so `ruix graph` can be built from IR without a daemon. Grafts are recorded (build.rs:417-437), so referrer queries could feed `ruix lint --cve`.
   - Follow-up: add a `refs(referrer, reference)` table and a `size` column, then `ruix store referrers|size` and a DOT `ruix graph` from IR.

4. **`ruix system describe` lacks channel provenance.**
   - Severity: user-facing feature (reproducing a deployed system).
   - Effort: S.
   - Evidence: provenance holds only package→derivation (evaluator lib.rs:713-716; system.rs:736-782).
   - Follow-up: record the pull generation's lock (channels.rs:196, `lock.to_text()`) in the manifest provenance at `system build` time and print it, as Guix does (system.scm:536-547).

5. **No deduplication.**
   - Severity: convenience.
   - Effort: M.
   - Evidence: nothing in `crates/store` hard-links or deduplicates.
   - Design effect: static musl builds have fewer shared `.so` files, so the gain is likely smaller than in Guix.
   - Follow-up: measure duplicate bytes in a CI store before investing.

6. **No generic copy or import of arbitrary store items.**
   - Severity: convenience.
   - Effort: S.
   - Evidence: `deploy` handles generations only (system.rs:472-482). Import happens only through `system receive` or a `file://` substitute URL.
   - Follow-up: `ruix copy --to|--from <host> <path>...`, reusing `store missing`, `publish_paths` and `add_paths` (transfer.rs:55-82).

---

## Top three shortfalls (all areas)

1. **The daemon builds as host root (no build users, no unprivileged-daemon mode), and v3 network derivations share the host network.** Severity security/correctness, effort M. ruix's unprivileged Bubblewrap design makes running the daemon as a non-root store owner cheap. (Area 1, shortfall 1; Area 2, shortfall 2.)
2. **The whole-store exclusive lock and global daemon mutex, with no temp roots.** There are no concurrent builds or users, a hung build blocks everything (no timeouts), and GC can collect a client's fresh build between the `build` and `add-root` requests. Severity security/correctness and user-facing, effort L (S for the race and the timeouts). (Area 1, shortfalls 2 and 3; Area 2, shortfall 1.)
3. **Store maintenance gaps.** No repair (and a corrupt live path blocks GC), no persistent build logs, seeds never collected, and system generations cannot be deleted. Severity security/correctness and user-facing, effort S–M each. (Area 1, shortfall 4; Area 2, shortfall 3; Area 3, shortfall 1.)

Where ruix is stronger than Guix:
- Sources are fetched by the orchestrator with no network in the sandbox (ir-v5.md:38-40).
- Clients cannot choose substitute servers (daemon.rs:9-15).
- The ELF closure is audited before execution (builder lib.rs:539-557).
- The reference scan is strict (build.rs:857-860).
- Every output is re-verified on reuse (build.rs:525-541).
- Fixed-output paths are bound to the derivation ID (common lib.rs:646-659).
- There is no unsandboxed fallback (contracts.md:115).

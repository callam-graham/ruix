# A CI service for ruix (design, Phase 26)

Status: design reviewed by the maintainer (2026-12-19; decisions at the
end). Nothing here is built yet; the milestones say in which order it
would be. Hosting CI on the maintainer's own machines is a goal of 1.0.

## Why

ruix's chain is built on GitHub Actions (`chain.yml`): one 6-hour job per
stage on a 4-core, 16 GB runner, publishing signed substitutes to GitHub
releases. Phase 26 made it cheaper (each stage now substitutes what it
needs from the releases instead of moving a 17 GB store artifact, and
evaluation is several times faster), but the limits stay:

- **Six hours a job, 16 GB of memory.** SurrealDB's build barely fits
  (`docs/roadmap-after-phase7.md`, "SurrealDB"); the graphical desktop
  (Mesa with LLVM, Phase 27) and the final from-seed rebuild will push
  harder. Long stages are split by hand to fit.
- **No machine of our own.** QEMU gates run by hand on the development
  host, under TCG (no KVM in the LXC container); CI does not run them.
- **Keys on someone else's machine.** The substitute key is a GitHub
  secret; every CI step could read it.
- **Everything is a stage.** A recipe change rebuilds a stage chosen by
  hand (`from_stage`); there is no view of which derivations changed, which
  failed, or since when.

The maintainer's homelab will have a build host (devhost: the whole
machine, with KVM) running `ruix daemon` and the substitute server
(`substitute-server-service-type`, Phase 25). A CI service on it is the
missing piece, as Cuirass is for Guix (Guix manual, "Continuous
Integration"; Hydra for Nix).

## What it does

For each new commit of a channel (this repository, and the private
homelab channel):

1. **Fetch and authenticate** the commit as `ruix pull` does
   (`ruix-channel`: SSH-signed commits, `.ruix-authorizations`, the
   channel introduction). Unauthenticated commits are never evaluated;
   pull requests from others are evaluated only when a maintainer asks,
   and their outputs are never signed.
2. **Evaluate** the commit's *jobs*: every entry module (`scheme/chains`,
   `scheme/packages`) and every operating system (`scheme/systems`, and
   the homelab's machines), each into its build plan (IR v5), in parallel
   threads (each with its own Steel engine, as `check-recipes` now does).
   The result is the set of derivations each job needs. Evaluation is
   already sandboxed (the restricted Steel language) and takes seconds.
3. **Schedule** what is missing: derivations whose outputs are neither in
   the build host's store nor in a trusted substitute, in dependency order,
   each built once however many jobs need it. Derivations unchanged since
   the last commit cost nothing.
4. **Build** through `ruix daemon` (sandboxed, as the `ruix-daemon`
   account, with `--max-silent-time` and `--timeout`), keeping every log
   (`ruix log`). Later, other machines (pve1) as build workers (below).
5. **Test**: a job may be a *test* as well as a build: the QEMU gates
   (`bootstrap/test-qemu-*.sh`), with KVM, against the commit's outputs,
   their logs kept like build logs.
6. **Publish** each new output, signed by the CI key, into the
   substitute server's directory (`ruix publish`, served by `ruix serve`),
   and mirror what should be public to the GitHub releases
   (`bootstrap/publish-substitutes.sh`, which already skips what is
   there).
7. **Report**: a commit status on GitHub per job (success, failure, with
   a link), a read-only web view (commits, jobs, derivations, logs,
   history of a job), a JSON API for scripts, and the maintainer notified
   when a job that passed starts failing.

GitHub Actions keeps the quick checks (`ci.yml`: fmt, check, tests,
`check-recipes`), the documentation, and the from-seed reproductions on
fresh machines (`reproduce.yml`, `reproduce-r4.yml`, whose point is a
machine that is not ours). `chain.yml` stays as a fallback until the
service has built the chain from the seed itself.

## Parts

| Part | Where | Notes |
|---|---|---|
| `ruix ci serve` | new crate `ruix-ci` | the coordinator: polls channels (and takes GitHub push webhooks to poll sooner), evaluates, schedules, records |
| database | SQLite, `/var/lib/ruix-ci/ci.sqlite` | the store already uses SQLite; one writer (the coordinator) |
| builds | the machine's `ruix daemon` | no new builder: the coordinator is a daemon client, as `ruix build` is |
| workers | later: other machines' daemons over SSH | send inputs with `ruix store missing` / `ruix system receive`, as `ruix deploy` does; fetch outputs back the same way |
| signing | the coordinator, key in `/run/secrets` | the key never enters the store or a build sandbox; only the coordinator reads it |
| web view and API | `ruix ci serve` on localhost, behind `ruix-proxy` | static HTML (no JavaScript needed) and JSON |
| service type | `ci-service-type` (`scheme/lib/services/ruix.scm`) | its own account, the jobs declared in the system configuration |

Declared like every other service:

```scheme
(service ci-service-type
         (ci-configuration
          (ci-channel "ruix" "https://github.com/callam-graham/ruix"
                      (ci-jobs "scheme/chains" "scheme/packages" "scheme/systems")
                      (ci-tests "bootstrap/test-qemu-router.sh" "bootstrap/test-qemu-ddns.sh"))
          (ci-channel "homelab" "ssh://git@devhost/ruix-homelab"
                      (ci-jobs "systems"))
          (ci-github-status "callam-graham/ruix")   ; token: /run/secrets/ruix-ci/github-token
          (ci-publish-to "/var/lib/ruix-substitutes")))
```

### Data model

- `commits`: channel, commit, authenticated (yes/no), when seen.
- `evaluations`: commit, started, finished, status, error.
- `jobs`: evaluation, name (the module or system path), kind (build or
  test), the derivation IDs of its roots, status.
- `builds`: derivation ID (unique), status (queued, building, built,
  failed, timed out, substituted), worker, started, finished, log path,
  the output paths. A build is shared by every job that needs it.
- `job_builds`: which builds each job waits on.

A job's status follows from its builds: it fails as soon as one fails,
passes when all are built (and its test passed).

## Security

- **Only authenticated commits** run: the channel's own rules decide, as
  for `ruix pull`. A commit that is not signed by an authorised key is
  recorded and never evaluated.
- **Evaluation is pure**: recipes cannot read files, run programs or reach
  the network (the checked Steel language), so a hostile commit can at
  worst make evaluation fail.
- **Builds are sandboxed** by the daemon (no network except fixed-output
  fetches, which are checked by hash), as now.
- **Tests run in QEMU**: a gate's machines are throwaway images; the test
  script runs as the CI account, outside the store, with no secrets but
  the ones it makes.
- **The signing key** is read only by the coordinator, which signs only
  outputs the daemon built and registered. Later the key can move to a
  hardware token.
- **Outputs of pull requests** from others are never signed or
  published.
- **The GitHub token** can only set commit statuses (a fine-grained token
  with that permission).

## Compared with Cuirass and Hydra

- Like Cuirass: specifications are declared in the system configuration
  (`cuirass-service-type`); it evaluates channels and builds through the
  daemon; it serves results over HTTP.
- Unlike Cuirass: channels are authenticated before evaluation (Cuirass
  builds what the specification names); the web view is static HTML; one
  process and SQLite instead of PostgreSQL; tests (QEMU gates) are jobs
  of the same kind as builds; GitHub commit statuses are built in.
- Like Hydra: builds are shared between jobs by derivation, and remote
  workers are fed over SSH. Unlike Hydra: no Perl, no PostgreSQL.

## Milestones

1. **Coordinator on one machine**: `ruix ci evaluate <channel> <commit>`
   (jobs and missing derivations, as JSON) and `ruix ci serve` building
   through the local daemon, recording builds and logs in SQLite.
   `ci-service-type`. Gate: a QEMU machine with the daemon builds a test
   channel's two commits; the second builds only what changed.
2. **Publishing and statuses**: signed outputs into the substitute
   directory, commit statuses on a test repository, the web view.
3. **Tests**: QEMU gates as jobs, with KVM on devhost.
4. **Workers**: other machines' daemons over SSH.
5. **Taking over the chain**: the service builds the whole chain from the
   seed on devhost and publishes the substitutes; `chain.yml` is retired
   to a monthly check.

## Decisions (maintainer's review, 2026-12-19)

- **Public substitutes stay on GitHub releases** for now, built by
  `chain.yml` on GitHub's free runners. The service takes over the chain
  (milestone 5) before 1.0: hosting CI on the maintainer's own machines
  is a goal of the 1.0 release. GitHub releases may stay as a mirror.
- **devhost's uplink** is ample for mirroring multi-GB outputs.
- **Private channel outputs** are served by a substitute server
  (`substitute-server-service-type`) that must run on any ruix machine,
  not only devhost: the coordinator publishes into a directory, and that
  directory may be served locally or copied to another machine's server.
  At first devhost serves them, reached over WireGuard.

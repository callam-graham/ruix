# C. Grafts, substitutes, channels, profiles: ruix vs Guix

`GUIX/` is Guix master at commit 173a766c468d5e992c000f202337cadd1674815a (2026-12-10); `RUIX/` is this repository at commit 824d3d1. Citations are `path:line` and were checked by reading the line. See [the summary](../guix-comparison.md) for provenance and the ranked shortfalls.

---

## 1. Grafts

### Guix

- **Declaration.** A package gets a `replacement` field (`GUIX/guix/packages.scm:647`). The field is `innate`, so it is not inherited (`GUIX/guix/packages.scm:645-648`). The manual's example is `(replacement bash-fixed)` (`GUIX/doc/guix.texi:59951`). There is also a `--with-graft=PACKAGE=REPLACEMENT` transformation (`GUIX/guix/transformations.scm:1098`, `:1225`).
- **Transparent substitution.** When `%graft?` is true, `package->bag` swaps in the replacement (`GUIX/guix/packages.scm:1824`). `package->derivation` collects `bag-grafts`, which are every direct or indirect dependency that has a replacement (`GUIX/guix/packages.scm:1945-1990`). It then wraps the derivation in `graft-derivation` (`GUIX/guix/packages.scm:2111-2120`). Users keep naming `bash` and get the grafted closure.
- **Recursive application.** `cumulative-grafts` walks the dependencies that the *built* outputs actually reference (`non-self-references`, `GUIX/guix/grafts.scm:164-177`). It builds the ungrafted item first if needed (`:171`). It grafts every intermediate package that refers to a grafted item (`GUIX/guix/grafts.scm:241-312`). It applies only the subset of grafts that matter (`:296-299`), and it memoises per store connection (`:179-200`, `:314-330`). The manual states that "grafting is recursive" (`GUIX/doc/guix.texi:59963` context, `:59955-59962`).
- **Rewriting.** `graft-derivation/shallow` is a `#:local-build? #t #:substitutable? #f` derivation (`GUIX/guix/grafts.scm:150-158`). `rewrite-directory` maps nix-base32 hashes to replacement `hash-name` strings. It requires equal lengths (`GUIX/guix/build/graft.scm:306-336`) and rewrites regular files and symlink targets (`:345-369`). It renames files whose names are store basenames (`:280-299`, `:374`). It also finds references encoded as UTF-16 and UTF-32 (`:60-82`, `:136-140`). After grafting it runs hooks, by default `graft-debug-links` (`:376-378`).
- **Opt-out.** `--no-grafts` exists (`GUIX/guix/scripts/build.scm:177`, `:292`). `%graft?` defaults to `#t`, and `without-grafting` exists (`GUIX/guix/store.scm:1905-1919`). `guix package`, `pull`, `environment` and `pack` all honour it (`GUIX/guix/scripts/package.scm:1088`, `pack.scm:1797`).
- **Limits.** Name and version must have the same length. A shared library replacement must keep its SONAME and stay ABI-compatible (`GUIX/doc/guix.texi:59963-59969`).

### ruix

- **Steel form.** `(graft name system original replacements)` builds a `builtin-derivation "graft"`. Its inputs are `original`, `old-<i>` and `new-<i>`, and it has one output `out` (`RUIX/scheme/core/records.scm:156-172`). IR validation enforces that shape (`RUIX/crates/common/src/lib.rs:676-700`). `graft` is one of two builtins (`RUIX/crates/common/src/lib.rs:40`).
- **Execution.** The orchestrator runs it with no sandbox (`RUIX/crates/store/src/build.rs:414-416`; `RUIX/docs/security-updates.md:18-20`).
  - It replaces the full `/ruix/store/<hash>-<name>-out` path strings and requires equal lengths (`RUIX/crates/store/src/build.rs:1009-1013`).
  - It rewrites the original's own path to the graft's path only when the two have the same length. Otherwise a self-reference is an error (`:993-1000`).
  - It copies the tree, rewriting file contents and symlink targets and keeping permissions (`:1066-1087`), using a naive byte scan (`:1024-1039`).
- **Records.** Each graft is recorded in a `grafts` table (`RUIX/crates/store/src/build.rs:417-436`, `RUIX/crates/store/src/lib.rs:72`). `ruix system describe` lists the grafts in a generation's closure (`RUIX/crates/cli/src/system.rs:735-780`).
- **Use.** The homelab graft moves `homelab-profile` from `cyhm-config-1.0` to `-1.1` (`~/Projects/ruix-homelab/scheme/lib/homelab.scm:87-90`). The system then has to name `homelab-profile-grafted` explicitly. That generation is deployed over SSH and checked by `ruix system describe` (`RUIX/bootstrap/test-qemu-homelab.sh:172-184`). Test: `RUIX/crates/cli/tests/phase12_grafts.rs:102`.
- **Documented limit.** Static linking means a graft cannot fix code compiled into a binary (`RUIX/docs/security-updates.md:31-35`).

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Byte-level reference rewriting | `guix/build/graft.scm:301-374` | `crates/store/src/build.rs:978-1087` | present | Equal-length constraint in both |
| Declaring a fix on the package (`replacement`) | `guix/packages.scm:647` | none | missing | ruix's graft is a separately named package |
| Transparent use (users keep naming the original) | `guix/packages.scm:1824`, `:2111` | none | missing | The consumer must name the graft package |
| Recursive propagation through dependents | `guix/grafts.scm:241-312` | none | missing | Only `original`'s own output is rewritten. Dependents of `original` are not regrafted |
| Applicability check on actual references | `guix/grafts.scm:164-177`, `:296` | n/a | missing | |
| `--no-grafts` / `without-grafting` | `guix/scripts/build.scm:292`, `guix/store.scm:1914` | none | different by design | Naming `original` instead of the graft is the opt-out |
| `--with-graft` transformation | `guix/transformations.scm:1098` | none | missing | |
| UTF-16 and UTF-32 reference detection | `guix/build/graft.scm:60-82` | none | missing | ruix matches ASCII bytes only |
| Renaming files named after store items | `guix/build/graft.scm:280-299` | none | missing | |
| Post-graft hooks (debug links) | `guix/build/graft.scm:376-378` | none | missing | ruix has no debug outputs anyway |
| Graft provenance in system description | none equivalent | `crates/cli/src/system.rs:769-780` | ruix extra | |
| Graft substitutable | `#:substitutable? #f` (`grafts.scm:156`) | ordinary output | different by design | ruix publishes every output |

### Shortfalls

1. **Grafts do not propagate.**
   - Severity: security/correctness.
   - Effort: M.
   - Details: to patch a library used by N packages, each consumer and each consumer of those consumers needs a hand-written `graft`, and the system configuration must be edited to name the grafted roots. Missing one leaves the vulnerable path in the closure with no warning.
   - Design: Steel-to-static-IR helps. The evaluator sees the whole derivation graph, so a pass that rewrites the graph at IR time is feasible. Guix by contrast queries references of built outputs. ruix records runtime references in the store, so "graft only where actually referenced" can reuse them.
   - Follow-up: add a `replacement` attribute to package records. Add an IR pass that, for each root, finds dependencies with replacements (consulting recorded references after build) and emits `graft` derivations bottom-up. Add `--no-grafts`.
2. **No warning when a vulnerable original is still referenced.**
   - Severity: security/correctness.
   - Effort: S.
   - Details: `ruix system describe` shows grafts but does not flag generations whose closure still contains a path that some graft replaces.
   - Follow-up: in `system describe` and `lint`, flag closure members that appear as `old-*` in any recorded graft.
3. **Static linking narrows what grafts can fix.**
   - Severity: security/correctness.
   - Effort: L. This is a design consequence.
   - Details: musl and static linking hurt here. A libc or OpenSSL CVE in statically linked BusyBox or OpenSSH needs a rebuild of every static consumer (`RUIX/docs/security-updates.md:31-35`). Guix's main graft use case, replacing a shared library, mostly does not apply to ruix.
   - Follow-up: document a "rebuild set" query: the reverse dependencies of a package that link it statically. Consider dynamic linking for a few security-critical libraries, or accept that rebuilds and substitutes are the patch path.
4. **ASCII-only scanning and no file renames.**
   - Severity: correctness.
   - Effort: S.
   - Follow-up: match Guix's UTF-16 and UTF-32 detection and apply it consistently to the reference scanner.

---

## 2. Substitutes, `challenge`, `weather`

### Guix

- **narinfo.** Fields cover path, URIs, compressions, file sizes and hashes, nar hash and size, references, deriver, system and signature (`GUIX/guix/narinfo.scm:72-92`). The signature must cover `StorePath`, `NarHash` and `References` (`:203-217`). `valid-narinfo?` checks it against the ACL (`:222-256`).
  - One narinfo can offer several compressions: gzip, lzip, zstd, xz, bzip2 and none (`:300-308`).
  - The client picks the best URI by size, or by decompression speed (`narinfo-best-uri`, `:362-372`; default fast decompression, `GUIX/guix/scripts/substitute.scm:228`). It monitors CPU usage (`:230-244`).
- **Client.**
  - Narinfo lookups are cached on disk with TTLs: 36 h positive, 2 min negative, 1 min transient (`GUIX/guix/substitutes.scm:72-90`). They honour the server's `Cache-Control` (`:264`) and are pipelined (`http-multiple-get`, `:304`).
  - A nar may come from an unauthorised mirror if its narinfo is *equivalent* to an authorised one (`GUIX/guix/substitutes.scm:397-418`; `equivalent-narinfo?`, `GUIX/guix/narinfo.scm:271-284`).
  - If a nar download fails, the client falls back to other caches (`GUIX/guix/scripts/substitute.scm:399-447`).
  - `--fallback` controls whether to build after a substitute failure (`GUIX/guix/scripts/build.scm:273`).
- **ACL.** `/etc/guix/acl` (`GUIX/guix/pki.scm:69-70`). `guix archive --authorize` adds a key (`GUIX/guix/scripts/archive.scm:87`, `:314-345`).
- **`guix publish`.** An HTTP server. Options: `--compression=METHOD:LEVEL` (repeatable), `--cache` (pre-baked nars), `--cache-bypass-threshold`, `--workers`, `--ttl`, `--negative-ttl`, `--nar-path`, `--advertise` (Avahi), `--user` and `--listen` (`GUIX/guix/scripts/publish.scm:80-110`, `:186-244`).
- **Discovery.** `guix discover` (Avahi, `GUIX/guix/scripts/discover.scm:20-28`). The daemon option `discover` adds the discovered URLs (`GUIX/guix/scripts/substitute.scm:598-606`; service field `GUIX/gnu/services/base.scm:2122`).
- **`guix challenge`.** Compares nar hashes from several servers and the local build (`GUIX/guix/scripts/challenge.scm:132-136`, `:334-337`). Its `--diff=MODE` lists differing files or runs diffoscope (`:285-313`, `:378-381`, `:462`). Related: `guix build --check` and `--rounds` (`GUIX/guix/scripts/build.scm:511`, `:267`).
- **`guix weather`.** Reports substitute availability for packages or manifests. Options: `--coverage[=COUNT]`, `--display-missing`, and the CI build queue (`GUIX/guix/scripts/weather.scm:368-384`, `:147-164`).

### ruix

- **Archive format.** `ruix-tree-v1` is a canonical tree stream whose SHA-256 is the store content hash. It records files, exec bit, directories and symlinks (`RUIX/crates/substitute/src/archive.rs:1-13`). It is zstd level 19 only (`RUIX/crates/substitute/src/pack.rs:24-25`) and split into parts of at most 1 GiB for GitHub's limits (`:21-22`).
- **Info document.** Fields are path, **derivation**, output, content hash, references, compression, archive size, parts and signatures. The signed message is everything before the first signature (`RUIX/crates/substitute/src/info.rs:1-19`). Signing is Ed25519 (`RUIX/crates/substitute/src/keys.rs:12`, `:86-135`).
- **Client.** Base URLs may be `https`, `http` or `file`, with no credentials (`RUIX/crates/store/src/substitute.rs:6-9`, `:36-50`). For each missing output it tries the URLs in order and takes the first trusted document (`:106-147`).
  - The document must name this derivation and output (`:190-193`).
  - References are substituted first, up to depth 64 (`:24-25`, `:233-243`).
  - Part hashes are checked while streaming, and the content hash is checked after unpacking and again after normalisation (`RUIX/crates/substitute/src/pack.rs:196-240`; `RUIX/crates/store/src/substitute.rs:265-279`).
  - On any failure it builds instead (`:199-204`).
- **Configuration.** `--substitute-urls` with `--trusted-keys`, `--substitutes <file>` or `--no-substitutes` (`RUIX/crates/cli/src/main.rs:321-324`, `:972-1015`). `<config>/substitutes` is INI-like with `url` and `trusted-key` lines (`RUIX/crates/cli/src/channels.rs:409-439`; `RUIX/docs/channels.md:33-46`). Daemon users cannot choose substitutes (`RUIX/docs/live-systems.md:177`).
- **Publishing.** `ruix publish <paths> --secret-key --to <dir>` writes static files for a closure and skips existing documents (`RUIX/crates/cli/src/main.rs:874-899`, `RUIX/crates/store/src/substitute.rs:286-300`). `ruix substitute-key generate` writes a 0600 key (`RUIX/crates/cli/src/main.rs:901-921`).
  - CI uploads to GitHub releases `substitutes-<stage>`, parts before info documents (`RUIX/bootstrap/publish-substitutes.sh:14-17`, `:47-57`).
  - The gate checks refusal of a tampered part, an altered document, an unsigned document, an untrusted signer, and a trusted signer with a wrong hash. It also rebuilds locally and compares (`RUIX/bootstrap/test-substitute-trust.sh:1-16`, `:220-228`).
- **Closest to weather.** `ruix store missing` lists stdin paths the store neither has nor can substitute (`RUIX/crates/cli/src/system.rs:325-350`). It is used by `deploy`.
- **Plans.** Challenge and weather appear in the roadmap as later work (`RUIX/docs/roadmap-after-phase7.md:214`, `:266-272`).

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Signed metadata, ACL of keys | `narinfo.scm:222`, `pki.scm:69` | `substitute/src/info.rs:126`, `channels.rs:409` | present | Keys are per-invocation or per-config, not a system ACL |
| Signature binds the derivation | `Deriver` optional, not mandatory (`narinfo.scm:209`) | `store/src/substitute.rs:190` | present (stronger) | |
| Content hash verification | `substitutes.scm:626` | `substitute/src/pack.rs:224-230` | present | |
| Multiple compressions, best choice | `narinfo.scm:300-372` | zstd only (`pack.rs:203`) | partial | |
| Narinfo cache with TTLs, pipelining | `substitutes.scm:72-90`, `:304` | none | missing | Every build re-queries each missing output on every URL |
| Equivalent narinfo from untrusted mirror | `substitutes.scm:397-418` | none | missing | Each document must be trusted itself |
| Nar fallback to other servers | `scripts/substitute.scm:399-447` | none | missing | Parts come only from the base that served the info |
| Build-on-failure policy | `--fallback` (`build.scm:273`) | always builds (`substitute.rs:199-204`) | different by design | |
| `archive --authorize`, system ACL | `archive.scm:314-345` | `--trusted-keys`/config file | different by design | |
| Publish server | `publish.scm` | static `ruix publish` to a directory | different by design | No server to run. No on-the-fly compression, TTL headers or cache baking |
| Publish options (compression, levels, cache, workers, ttl) | `publish.scm:80-110` | `--part-size` only | partial | |
| LAN discovery (Avahi) | `discover.scm`, `substitute.scm:598` | none | missing | |
| `challenge` | `challenge.scm:132`, `:285-381` | gate scripts only | missing | Two-store reproducibility lives in `bootstrap/test-source-chain.sh`, not a command |
| `build --check` / `--rounds` | `build.scm:511`, `:267` | none | missing | |
| `weather` (coverage, missing list) | `weather.scm:368-384` | `store missing` (paths only) | partial | |
| Key rotation and revocation | ACL file edits | key name in signature (`keys.rs:118-135`) | partial | No revocation list. Trust is the per-config key set |

### Shortfalls

1. **No `ruix challenge` or `build --check`.**
   - Severity: security/correctness.
   - Effort: S–M.
   - Details: reproducibility is checked only by CI workflows and gate scripts. A user cannot compare a published substitute with a local rebuild, or two servers, by command.
   - Design: help. Content hashes over `ruix-tree-v1` and derivation-bound info documents make the comparison direct. The per-step source bootstrap and recorded `outputs.txt` already supply reference hashes.
   - Follow-up: add `ruix challenge <module|path> [--substitute-urls]`, which fetches every server's info and compares content hashes with each other and with the local store. Add `ruix build --check`, which rebuilds into a scratch path and compares, with a per-file diff of the trees.
2. **No narinfo caching or negative cache, no request batching.**
   - Severity: convenience (performance).
   - Effort: S.
   - Details: the chain is split over many `substitutes-*` releases. A build issues `#missing × #urls` HTTP requests every time (`RUIX/crates/store/src/substitute.rs:106-147`).
   - Follow-up: add an on-disk info cache keyed by URL and basename, with positive and negative TTLs. Optionally publish a per-release index of basenames so one request covers a release.
3. **No mirror or equivalence fallback.**
   - Severity: user-facing feature.
   - Effort: S.
   - Details: parts must come from the same URL as the trusted document. An untrusted mirror (for example a homelab cache) cannot serve bytes for a document signed elsewhere.
   - Follow-up: accept parts from any URL when the info's signed content hash and part hashes match. The info already pins every part hash, so this is safe.
4. **No `weather`.**
   - Severity: user-facing feature.
   - Effort: S.
   - Follow-up: add `ruix weather <module>`, which evaluates, computes output paths, and reports availability per URL and the list of missing outputs. It can reuse `Substituter::has`.
5. **One compression and no publish server.**
   - Severity: convenience.
   - Effort: M.
   - Details: static files are deliberate (`RUIX/docs/roadmap-after-phase7.md:268-270`). The cost is no on-demand publishing of a local store, which `guix publish` gives homelabs.
   - Follow-up: an optional `ruix publish --serve`, or simply document serving the `--to` directory with any HTTP server. Consider adding an uncompressed or fast-zstd variant for LAN use.
6. **No LAN discovery.**
   - Severity: convenience.
   - Effort: M.
   - Follow-up: low priority. A static `substitutes` entry for a homelab mirror covers it.

---

## 3. Channels and authentication

### Guix

- **Channel record.** Fields are `name`, `url`, `branch` (default `master`), `commit`, `introduction` and `location` (`GUIX/guix/channels.scm:143-150`). Channel files are Scheme. They are evaluated in isolation unless `--unsafe-channel-evaluation` is given (`GUIX/guix/scripts/pull.scm:232-234`, `:917-941`). They can be fetched from URLs or SWHIDs, follow indirections (`--max-indirections`), and carry a trusted-channel check (`--allow-untrusted-channels`) (`:924-958`, `:212`, `:224-231`).
- **`.guix-channel` metadata.** It declares `dependencies`, `news-file`, `keyring-reference` and `url` (`GUIX/guix/channels.scm:277-283`, `:331-376`). Dependencies are resolved automatically (`:117-118`, `:396-399`).
- **Authentication.**
  - Commits carry OpenPGP signatures (`GUIX/guix/git-authenticate.scm:114-163`).
  - Keys come from a `keyring` branch, by default `keyring` (`GUIX/guix/channels.scm:285-288`; `GUIX/guix/git-authenticate.scm:261-290`).
  - `.guix-authorizations` is a versioned sexp of fingerprints (`GUIX/guix/git-authenticate.scm:166-173`).
  - A commit must be signed by a key in the **intersection** of its parents' authorizations (`:218-222`), and removing the file is refused (`:189-215`).
  - Introductions use `make-channel-introduction` (`GUIX/guix/channels.scm:196-199`). Authenticated commits are cached (`GUIX/guix/git-authenticate.scm:323-363`).
  - `guix git authenticate` is a command (`GUIX/guix/scripts/git/authenticate.scm`).
- **Downgrade protection.** `ensure-forward-channel-update` refuses updates that do not descend from the current commit, with a tamper hint (`GUIX/guix/channels.scm:568-598`). `--allow-downgrades` overrides it (`GUIX/guix/scripts/pull.scm:217`). Pulling from a mirror warns when the primary URL differs (`GUIX/guix/channels.scm:683-692`).
- **`guix pull`.** Options: `-C`, `-q`, `-e/--select`, `-x/--exclude`, `--url`, `--commit`, `--branch`, `--news`, `-l`, `--details`, `--roll-back`, `-S`, `-d`, `-p`, `--dry-run`, `--full` and the build options (`GUIX/guix/scripts/pull.scm:90-155`). It **builds Guix itself** from the channel into a profile (`build-from-source`, `GUIX/guix/channels.scm:820`; `channel-instances->manifest`, `:1073`).
- **News.** `<channel-news-entry>` has commit, tag, and multilingual title and body (`GUIX/guix/channels.scm:1271-1284`). `channel-news-for-commit` provides it (`:1341`), and `pull --news` displays it (`GUIX/guix/scripts/pull.scm:198`, `:326-345`).
- **`guix describe`.** Formats are `human`, `channels`, `channels-sans-intro`, `json` and `recutils` (`GUIX/guix/scripts/describe.scm:50-51`), plus `--profile` (`:71`).
- **`guix time-machine`.** Has the same channel options (`GUIX/guix/scripts/time-machine.scm:104-148`). It builds and runs the *old* Guix, with an oldest-commit guard (`:200-216`, `:246-249`).

### ruix

- **Configuration.** An INI-like `channels` file with `url`, `branch` (default `main`), `introduction`, `signer` and optional `commit` (`RUIX/docs/channels.md:20-31`). It is data, not code.
- **Authentication.** `RUIX/crates/channel/src/auth.rs:1-16`, `:116-175`.
  - The introductory commit must be signed by the introduction's signer and listed in its own `.ruix-authorizations` (`:136-149`).
  - Every later commit must be signed by a key listed by **each** parent, which is equivalent to Guix's intersection (`:160-171`).
  - Root commits and parents outside the introduced history are refused (`:153-165`).
  - A missing authorizations file means no keys, which fails closed (`:91-95`).
  - Signatures are SSH Ed25519, verified in-process (`RUIX/crates/channel/src/sshsig.rs`; `RUIX/docs/channels.md:121-127`). Keys sit inline in `.ruix-authorizations`, so there is no keyring branch (`RUIX/docs/channels.md:110-112`).
  - Authenticated commits are cached per introduction (`RUIX/docs/channels.md:128-130`).
- **Downgrade protection.** The new commit must descend from the previous one unless `--allow-downgrades` is given (`RUIX/crates/channel/src/state.rs:118-127`).
- **`ruix pull`.** Takes `--channels`, `--commit name=id`, `--allow-downgrades`, `--list-generations`, `--rollback` and `--switch-generation` (`RUIX/crates/cli/src/channels.rs:78-170`). Generations are lock files (`RUIX/docs/channels.md:145-153`). Recipes only: ruix is **not** rebuilt from the channel (`RUIX/docs/channels.md:97-98`).
- **`ruix describe`.** `--format text|lock` and `--generation` (`RUIX/crates/cli/src/channels.rs:185-210`).
- **`ruix time-machine`.** Authenticates the pins and runs the command in-process with that channel set, using the current binary (`RUIX/crates/cli/src/channels.rs:233-277`).
- **Cross-channel imports.** `channel:<name>/<path>` in `import` and `include-text` resolves through the channel set or `RUIX_CHANNEL_PATH`, and must stay inside the channel (`RUIX/crates/evaluator/src/language.rs:534-571`; `RUIX/crates/cli/src/channels.rs:290-305`). The depended-on channel must already be in the user's `channels` file.

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Introductions + authorizations file + per-parent rule | `git-authenticate.scm:175-258` | `auth.rs:116-175` | present | |
| Signature scheme | OpenPGP + keyring branch (`channels.scm:285`) | SSH Ed25519 inline keys | different by design | Simpler. Refuses GitHub web commits |
| Refuse removing authorizations file | `git-authenticate.scm:189-215` | fails closed (`auth.rs:94`) | present | Effect differs, but it is safe |
| Authenticated-commit cache | `git-authenticate.scm:323-363` | `docs/channels.md:128` | present | |
| Downgrade protection | `channels.scm:568-598` | `state.rs:118-127` | present | |
| Mirror and primary-URL warning | `channels.scm:683-692` | none | missing | |
| Channel dependencies (`.guix-channel`) | `channels.scm:331-399` | `channel:` imports, manual config | partial | No automatic fetch of depended-on channels |
| Channel news / `pull --news` | `channels.scm:1271-1341`, `pull.scm:198` | none | missing | |
| `pull --select/--exclude/--url/--branch/--dry-run/-d` | `pull.scm:90-155` | `--commit`, `--channels` only | partial | No pull-generation deletion |
| Self-update (`pull` builds the tool) | `channels.scm:820`, `:1073` | none (`docs/channels.md:97-98`) | missing | R5 builds ruix from source but is not wired to pull |
| `time-machine` runs the old tool | `time-machine.scm:200-249` | current binary | partial | Old recipes are read by the new evaluator |
| `describe` formats | `describe.scm:50-51` | text, lock | partial | No JSON or channels-code output |
| Channel files from URL, indirections, isolation | `pull.scm:917-958` | n/a (data format) | different by design | ruix avoids the evaluation risk entirely |
| `git authenticate` for arbitrary repos | `scripts/git/authenticate.scm` | none as a command | missing | Logic exists in the crate |

### Shortfalls

1. **`pull` does not update ruix itself, and `time-machine` uses the current binary.**
   - Severity: security/correctness.
   - Effort: M–L.
   - Details: a fix to the evaluator, store or substitute verification only reaches users by an out-of-band binary update. Old recipes may evaluate differently under a newer evaluator, which weakens time-machine reproducibility (`RUIX/docs/channels.md:97-98`).
   - Design: mixed. Static IR (IR v5 frozen) helps, because old recipes keep producing the same derivations while the IR version is stable. The Rust daemon and `ruix-init` raise the stakes of an outdated binary. R5's source-built ruix (`scheme/chains/r5.scm`) is the building block.
   - Follow-up: make `pull` build or substitute `ruix` from the pulled commit's `scheme/lib/ruix-self.scm` into a "current" profile and exec it. Make `time-machine` exec the pinned commit's ruix.
2. **No channel news.**
   - Severity: user-facing feature.
   - Effort: S.
   - Details: security updates and breaking changes, such as grafts and IR bumps, have no in-band announcement.
   - Follow-up: add a `news` file format keyed by commit, and `ruix pull --news`.
3. **Channel dependencies are not declared.**
   - Severity: user-facing feature.
   - Effort: S–M.
   - Details: `ruix-homelab` depends on `ruix` only by convention. Users must configure both, with no introduction carried along.
   - Follow-up: add a `.ruix-channel` file listing dependencies with URL, introduction and signer, auto-added by `pull`. Detect conflicting pins.
4. **Pull generations cannot be deleted.**
   - Severity: convenience.
   - Effort: S.
   - Details: there is no `pull --delete-generations` (`RUIX/crates/cli/src/channels.rs:80-84`). Pinned refs and `trees/` grow without bound.
   - Follow-up: add it, and unpin the refs and trees of deleted generations.
5. **No mirror awareness or `describe --format json`.**
   - Severity: convenience.
   - Effort: S.

---

## 4. Profiles, `home`, `shell`, `pack`, containers

### Guix

- **Profiles are store derivations.** `profile-derivation` builds them with hooks (`GUIX/guix/profiles.scm:2008-2016`). The default hooks cover info dir, man database, fonts, CA bundle, GLib schemas, GTK caches, XDG databases and others (`:1991-2006`). Collisions are checked per entry name (`:335-345`, with `--allow-collisions` at `:2055`). File collisions in `union-build` warn and choose one (`GUIX/guix/build/union.scm:118-124`).
- **Search paths.** Packages declare search paths, which are written to `etc/profile` (`GUIX/guix/build/profiles.scm:61-102`, `:227-228`; `manifest-search-paths`, `GUIX/guix/profiles.scm:775`). Propagated inputs are included (`:270`, `:398`).
- **`guix package`.** Options include `-i`, `-e`, `-f`, `-r`, `-u`, `--do-not-upgrade`, `-m MANIFEST`, `-l`, `--list-profiles`, `-d`, `-S`, `--search-paths`, `--export-manifest`, `--export-channels`, `--allow-collisions`, `-s`, `-I`, `-A` and `--show` (`GUIX/guix/scripts/package.scm:506-656`).
- **`guix shell` / `environment`.** `GUIX/guix/scripts/environment.scm:202-309`, `GUIX/guix/scripts/shell.scm:117-149`.
  - `--pure`, `-E`, `--search-paths`, `-m` and `-D` (development inputs).
  - `-C` (container), `-N` (network), `-W` (nesting), `-P`, `-u USER`, `--no-cwd`, `--share`, `--expose`, `-S` (symlinks) and `-F/--emulate-fhs` (FHS layout plus `ld.so.cache`, `GUIX/guix/scripts/environment.scm:452`, `:509-554`).
  - Automatic `guix.scm` and `manifest.scm` loading from authorised directories (`GUIX/guix/scripts/shell.scm:207-219`, `:276-299`).
  - A cached profile GC root, with `--rebuild-cache` (`:71`, `:242-245`).
- **`guix pack`.**
  - Formats: tarball, squashfs, docker, deb, appimage and rpm (`GUIX/guix/scripts/pack.scm:1439-1446`).
  - Compressors: gzip, lzip, xz, bzip2, zstd and none (`GUIX/gnu/compression.scm:45-61`).
  - Options: `-R` relocatable, which uses user namespaces, PRoot or fakechroot (`GUIX/guix/scripts/pack.scm:1667`, `:1183-1204`), `--entry-point`, `-A`, `--max-layers`, `-S`, `--save-provenance`, `--localstatedir` and `--profile-name` (`:1476-1612`).
- **`guix home`.** Actions are search, edit, container, reconfigure, roll-back, describe, list-generations, switch-generation, delete-generations, build, import, extension-graph and shepherd-graph (`GUIX/guix/scripts/home.scm:107-131`). There are 32 home service modules (`GUIX/gnu/home/services/`).
- **`guix system container`.** Listed among the system actions (`GUIX/guix/scripts/system.scm:1244`). It runs a whole OS in namespaces with optional shared network (`GUIX/gnu/system/linux-container.scm:54-73`, `:209`).

### ruix

- **Profiles.** Live in the state directory, **not** in the store. Each generation is a union directory of symlinks plus a `ruix-profile-v1` JSON manifest (`RUIX/crates/cli/src/profile.rs:1-18`). Each package is a GC root (`:330-345`).
  - `union` refuses any file collision (`RUIX/crates/cli/src/profile.rs:183-237`).
  - Commands are `install`, `remove`, `upgrade`, `list-generations`, `roll-back`, `switch-generation` and `delete-generations` (`RUIX/crates/cli/src/main.rs:468-474`; `RUIX/crates/cli/src/profile.rs:587-756`).
  - Packages are `<module.scm>[:<root>]` (`RUIX/docs/profiles.md:7-12`).
  - Under a daemon, profiles are per-user in the shared store (`RUIX/crates/cli/src/profile.rs:375-415`).
  - There are no search paths, propagated inputs, profile hooks or `etc/profile`. A grep for search-path or propagat in `crates/cli/src` and `crates/common/src` finds nothing.
- **`ruix shell`.**
  - Bubblewrap with `--unshare-user`. Without `--container` it rebuilds the host root with the user store at `/ruix/store` and keeps the environment with the profile first on `PATH` (`RUIX/crates/cli/src/shell.rs:120`, `:168-175`, `:186-216`).
  - `--container` adds `--unshare-all`, a private `/proc`, `/dev` and `/tmp`, only the closure bound read-only, and `/bin`, `/sbin` and `/lib` links into the profile. It binds the cwd, clears the environment to `PATH`, `HOME=/tmp`, `RUIX_PROFILE` and `TERM`, and `--network` shares the network and `resolv.conf` (`:122-166`; `RUIX/docs/profiles.md:62-89`).
  - The union for named packages is built per run in a temporary directory (`RUIX/crates/cli/src/shell.rs:72-80`).
- **`ruix pack`.** `--format tarball|oci` only (`RUIX/crates/cli/src/pack.rs:223`), plus `--symlink/-S`, `--entry-point` and `--tag` (`RUIX/docs/profiles.md:91-115`).
  - Output is reproducible: sorted entries, root-owned, mtime 1 (`RUIX/crates/cli/src/pack.rs:23`).
  - OCI is one uncompressed layer plus a Docker `manifest.json`, with `Env PATH` and `Entrypoint` (`:265-290`).
  - Not relocatable (`RUIX/docs/profiles.md:109-110`, `:120`).
- **`home`.** Not implemented (`RUIX/docs/profiles.md:119`).
- **System containers.** None. Systems run as disk images under QEMU (`ruix image`).

### Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Per-user profiles with generations, rollback, delete | `scripts/package.scm:563-586` | `profile.rs:330-370`, `:756` | present | |
| Profile as store object built by derivation | `profiles.scm:2008` | union in the state dir (`profile.rs:183`) | different by design | Cannot be substituted, referenced or packed as a unit |
| Profile hooks (CA bundle, fonts, man, ...) | `profiles.scm:1991-2006` | none | missing | |
| Search paths / `etc/profile` / `--search-paths` | `build/profiles.scm:61-102`, `profiles.scm:775` | none | missing | |
| Propagated inputs | `profiles.scm:270`, `:398` | none | missing | |
| Collision handling | warn and pick (`union.scm:118-124`), `--allow-collisions` | hard refusal (`profile.rs:210`) | partial | |
| Declarative manifest (`-m`, `--export-manifest`) | `scripts/package.scm:567`, `:604` | a recipe module root can stand in | partial | |
| Package search / show / list-available | `scripts/package.scm:641-656` | none | missing | |
| `shell` non-container, `--container`, `--network` | `environment.scm:112-114` | `shell.rs:120-175` | present | |
| `--pure` (non-container) | `environment.scm:101` | none | missing | Environment is kept |
| `-D` development inputs | `shell.scm:125` | none | missing | |
| `--share/--expose/--no-cwd/-u/-W/-P` | `environment.scm:263-296` | none | missing | |
| `--emulate-fhs` | `environment.scm:452`, `:509-554` | `/bin`, `/sbin`, `/lib` links only (`docs/profiles.md:77-79`) | partial | |
| `guix.scm` auto-load, cache | `shell.scm:207-299` | none | missing | |
| `pack` tarball, docker/OCI | `pack.scm:1441-1443` | `pack.rs:223` | present | Reproducible |
| `pack` squashfs/deb/rpm/AppImage | `pack.scm:1442-1446` | none | missing | |
| `pack` compression options | `gnu/compression.scm:45-61` | none (uncompressed) | missing | |
| `pack -R` relocatable | `pack.scm:1667`, `:1183-1204` | none (`docs/profiles.md:120`) | missing | |
| `--max-layers`, `--save-provenance` | `pack.scm:1478`, `:1599` | none | missing | |
| `guix home` | `scripts/home.scm:107-131` | none (`docs/profiles.md:119`) | missing | |
| `guix system container` | `scripts/system.scm:1244`, `linux-container.scm:209` | none | missing | |

### Shortfalls

1. **No search paths or propagated inputs.**
   - Severity: user-facing feature.
   - Effort: M.
   - Details: `ruix shell` sets only `PATH` (`RUIX/crates/cli/src/shell.rs:155-175`). Profiles cannot supply compilers, libraries, `PKG_CONFIG_PATH`, `SSL_CERT_FILE` and similar. This blocks development shells and anything that relies on environment discovery.
   - Design: static IR helps. Search-path specs can be plain IR data on package records, and Rust can union them.
   - Follow-up: add `search-paths` and `propagated` fields to package records. Write `etc/profile`. Add `ruix shell` and `install --search-paths`.
2. **Profiles are not store objects and have no hooks.**
   - Severity: user-facing feature.
   - Effort: M.
   - Details: the union is built by the CLI in the state directory, so it is not content-addressed, not substitutable, and not reusable by `pack` or `system`. There are no CA-bundle, man-db or font hooks; `ca-certificates` is a package, but no hook assembles a bundle.
   - Follow-up: make the profile a `profile` builtin derivation, like `graft` and `unpack`, with a small hook set. Start with the CA bundle and man index.
3. **No `ruix home` and no system containers.**
   - Severity: user-facing feature.
   - Effort: L.
   - Details: per-user dotfiles and services and lightweight system testing are absent. QEMU is the only way to run a system.
   - Design: the Rust supervisor helps. `ruix-init` already reads a manifest and serves a control socket, so running it as PID 1 inside a Bubblewrap PID namespace for a container is a short step. Home services would need a per-user `ruix-init` mode.
   - Follow-up: add `ruix system container <generation>` running `ruix-init` in namespaces (the existing `bootstrap/test-pid1-supervisor.sh` does much of this). Defer `home`.
4. **No relocatable packs, compressed packs or other pack formats.**
   - Severity: user-facing feature.
   - Effort: M.
   - Details: packs require `/ruix/store` at the root.
   - Design: static musl helps. Statically linked binaries need no loader rewrites, so a user-namespace relocation wrapper (Guix's `-R`) is simpler. Squashfs and compression are straightforward.
   - Follow-up: add `--compression zstd|gzip`, `--format squashfs`, and `-R` with a static user-namespace wrapper.
5. **No `--pure`, `-D`, `--share/--expose` or manifest files for shell.**
   - Severity: convenience.
   - Effort: S each.
   - Follow-up: add `--pure` (`--clearenv` without the container), `--share` and `--expose` (bwrap `--bind` and `--ro-bind`), and a `ruix.scm` auto-load guarded by an authorised-directories file.
6. **Hard collision refusal.**
   - Severity: convenience.
   - Effort: S.
   - Follow-up: add `--allow-collisions` with a deterministic choice and a warning.
7. **Stale documentation.**
   - Severity: convenience.
   - Effort: S.
   - Details: `RUIX/docs/profiles.md:121-123` still lists "Deleting old generations" and "A shared store for several users" as not done. Both now exist (`RUIX/crates/cli/src/profile.rs:756`; daemon, `RUIX/crates/cli/src/profile.rs:375-415`).
   - Follow-up: update the doc.

---

## Summary of statuses

- **Grafts:** partial. The rewriting mechanism is present. Replacement declaration, transparent use and recursive propagation are missing.
- **Substitutes:** present for core trust, which is arguably stronger through derivation binding. Caching, mirrors, compression choice and discovery are partial or missing. `challenge` is missing and `weather` is partial.
- **Channels:** present for authentication and downgrade protection. Self-update, news, declared dependencies and pull-generation deletion are missing or partial.
- **Profiles, shell and pack:** present at the core. Search paths and hooks, relocatable and other pack formats, `home` and system containers are missing.

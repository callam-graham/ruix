# Security updates, importers and homelab packages

Roadmap Phases 12 and 17. It covers keeping systems patched and growing
the package set.

See the [workspace dependency review](dependency-review.md) for the CI inventory and component decisions.

## Grafts

```scheme
(graft "homelab-profile-grafted" ruix-system "homelab-profile"
       (list (list "cyhm-config-1.0" "cyhm-config-1.1")))
```

A graft is a package made from another package's output, the `original`,
by rewriting references instead of rebuilding. Every occurrence of each
`old` package's store path, in file contents and symlink targets, becomes
the matching `new` one.

- **Builtin.** It runs in the orchestrator, like `unpack`, with no
  sandbox, so it is cheap. Its derivation takes inputs `original`,
  `old-<i>` and `new-<i>`.
- **Equal lengths.** Each old and new store path must be the same length,
  so their package names must be too (for example `cyhm-config-1.0` and
  `-1.1`). An output that refers to its own path also needs a graft name
  as long as the original's.
- **References.** The graft's references are scanned as for any build, so
  its closure names the new package, not the old one.
- **Records.** The store records each graft it builds. `ruix system
  describe <generation>` lists the grafts in a generation's closure,
  showing the original and the old → new replacements.

## Replacements: grafts that reach dependants (Phase 17)

```scheme
(replacement "openssl-3.5.10" "openssl-3.5.11")
```

A replacement declares that `new` fixes `old`, as Guix's `replacement`
field does. The names must be equally long, and the packages must have the
same outputs. After building, `ruix build` and `ruix system build` graft
every root whose **run-time closure** holds `old` (found through the
store's recorded references) onto `new`. The outputs in between are
grafted too, dependencies first and each once (Guix's cumulative grafts),
so a profile that links an application that loads the library is fixed
without naming either. Nothing is rebuilt: each graft keeps its original's
name and output, so its store path is as long as the original's.

- The replacement applies when `old` is in the plan's derivation closure;
  its `new` package is built with the roots.
- `--no-grafts` builds without them.
- `ruix lint` notes each replacement. A system built from an
  `operating-system` records them in its provenance, and `ruix system
  describe` warns when a generation's closure still holds a replaced
  package.
- Profiles (`ruix install`, `upgrade`) are grafted too, and so are builds
  through the shared daemon (`ruix daemon`): the daemon applies the
  replacements after building, as the store's owner, and the graft
  derivations follow from registered outputs, so a client cannot choose
  their contents.

**Limit.** ruix's system packages are statically linked, so a graft can
only fix what a package refers to at run time: configuration, data,
scripts, links in profiles, and dynamic libraries. A fix compiled into a
static binary needs a rebuild of that binary (and of nothing that only
links to it).

## `ruix lint`

```sh
ruix lint <module.scm>... [--network] [--cve]
```

- **Always:** reports plain-`http://` URLs, prebuilt binary sources, and
  sources with a single URL.
- **`--network`:** checks that some URL of every source answers.
- **`--cve`:** checks every pinned crates.io crate against the OSV
  database (api.osv.dev). It fetches each advisory. RustSec's
  informational ones (unmaintained, unsound) are warnings; the rest are
  errors, and the command fails.
The weekly workflow scans each isolated transport research lockfile under
  `docs/application-transport/*/Cargo.lock` separately from the root workspace.
- **`--cve`, system packages (Phase 17):** a package with a security
  identity, `(security-identity "busybox-1.38.0"
  "cpe:2.3:a:busybox:busybox:1.38.0")`, is checked against NIST's National
  Vulnerability Database. NVD returns every CVE for a product, so ruix
  matches each CVE's recorded versions and ranges itself. A CVE named in a
  vendored patch's file name or text (the `.patch` files of the package's
  build) counts as fixed. Open CVEs are errors. Responses are cached for
  12 hours (`~/.cache/ruix/nvd`); set `NVD_API_KEY` to raise NVD's rate
  limit. R2.12's system packages, the NTP BusyBox and R6's e2fsprogs and
  mtools have identities.
- **`--baseline <file>`:** CVE IDs in the file are known (notes, not
  errors). `security/cve-baseline.txt` lists the kernel CVEs NVD records as
  open for 6.12.121 (their ranges end at a later release, often in a newer
  branch only); the weekly `cve.yml` workflow fails on any CVE not in it.
  Crate advisory IDs (`RUSTSEC-…`, `GHSA-…`, outside `#` comments) work
  the same way, for advisories with no compatible fix in crates a package
  locks but does not build or cannot reach:
  `security/surrealdb-advisories.txt`, `security/selah-advisories.txt`,
  `security/imago-advisories.txt` and `security/wasm-tools-advisories.txt` record why each is not a risk in
  ruix's build.
- `ruix system describe <generation> --cve` checks the packages in a
  generation's closure the same way.

## Reproducibility (Phase 17)

- `ruix build --check`: rebuilds each root derivation (builtins aside) in
  a scratch store that holds only its inputs' closure, and reports any
  output whose content differs from the registered one.
- `ruix challenge <store-path | module.scm>... [substitute options]`:
  compares the local content hash of each output with what every
  substitute server signs for it (with a trusted key), as `guix challenge`
  does; a difference fails the command.
- `reproduce-r4.yml` (monthly, and on demand) compares every rebuilt output
  with the committed record; the same store path must have the same
  content.

## Test suites (Phases 17 and 19)

New packages run their test suites **in the build**, as Guix's build
systems do: `gnu-package` runs `make check` between `make` and `make
install` (`scheme/lib/bash/gnu-build.sh`), so a failing test fails the
package. `(without-tests "<why>")` turns it off, and the reason is required
and recorded in the build's environment (`TESTS_NOT_RUN_BECAUSE`).

The recorded bootstrap packages cannot gain a test step without changing
their recorded outputs, so their tests run in separate derivations,
`<name>-check`:

```scheme
(system-check-step "zlib-1.4" zlib-1.4-sh zlib-1.4-check-sh
                   ...the package's own system-step arguments...)
```

The check script (`scheme/lib/bash/zlib-1.4-check.sh`) is appended to the
package's build script and redefines `src_install` to run the tests and
write `check.log`. `scheme/chains/checks.scm` lists the checks;
`chain.yml` builds them after R2.12.

## `ruix refresh` and `ruix import crates`

```sh
ruix refresh <module.scm>...
ruix import crates <Cargo.lock> --name <list> [--origin <text>]
```

- **`refresh`** checks every pinned crate against the crates.io sparse
  index, and reports the newest semver-compatible release (what `cargo
  update` would pick) and the newest overall.
- **`import crates`** turns a lock file into the Steel list of pinned
  crates that Cargo builds on the source-built Rust use (`cargo-musl.sh`).
  It replaces `bootstrap/gen-crate-sources.py` and writes the same text.

The update cycle for a Rust package:
1. `refresh` reports updates, and `lint --cve` shows which are urgent.
2. Update the lock file upstream.
3. Re-run `import crates`.
4. Move the pinned commit.

## Channel dependencies

`(import "channel:<name>/<path>")` and `(include-text name
"channel:<name>/<path>")` read another channel's recipes. They resolve
through:
- the channel set (the current pull generation, or a time-machine run);
- or `RUIX_CHANNEL_PATH=name=dir:...`, for working from checkouts.

Paths must stay inside the channel. Derivation IDs depend on content, not
location, so the same commits give the same derivations whether the
recipes come from a pull or a checkout.

## Homelab packages: cyhm and the `ruix-homelab` channel

- **`cyhm-1.0.0`** (`scheme/lib/cyhm.scm`, `scheme/chains/cyhm.scm`),
  can-you-hear-me's dictation service, is in this channel. It is built
  from a pinned commit's GitHub archive
  (github.com/callam-graham/can-you-hear-me) by the source-built rustc
  1.98.1, with all 213 crates pinned (`cyhm-crates.scm`). To move it,
  check the new lock file with `ruix lint --cve --cargo-lock`, then update
  the commit, the archive's hash and `ruix import crates` output together.

A private channel holds what is specific to the homelab, and packages of
projects that stay private. It lives outside this repository, at
`~/Projects/ruix-homelab`, hosted for now as a private GitHub repository
(it moves to a self-hosted forge when the homelab is rebuilt on ruix, after
1.0), and imports `channel:ruix/scheme/lib/cyhm.scm`:

- **cyhm's configuration** is two versioned packages, `cyhm-config-1.0`
  and `-1.1`. The API token is a secret, so it is a system static file,
  not a store object.
- **A service profile** links them, and a graft moves it onto
  configuration 1.1 without a rebuild.

`bootstrap/test-qemu-homelab.sh` runs `cyhm serve` in QEMU from those
packages and deploys the graft over SSH.

## Findings

`ruix lint --cve` found real advisories at once:

- **ruix's own `Cargo.lock`:** five vulnerable crates.
  - `serde_json` 1.0.154 and `url` 2.5.8 had compatible fixes.
  - `rusqlite` 0.32 (`libsqlite3-sys`) and `ed25519-dalek` 2
    (`curve25519-dalek` 4) needed major updates. They built without code
    changes.
  - The lock file now passes. R5's pinned ruix commit still has the old
    lock file until the pin moves.
- **can-you-hear-me's `Cargo.lock`:** `serde_json` 1.0.154 has
  RUSTSEC-2026-0649, -0650 and -0659, fixed in 1.0.157 (`cargo update -p
  serde_json`).
- **CA certificates.** Running cyhm also showed that ruix systems had none.
  `scheme/lib/ca-certificates.scm` packages Mozilla's bundle; services
  point `SSL_CERT_FILE` at it.

### Dependency audit, 2026-12-09

A full pass over what ruix builds: `ruix lint --cve` on every lock file,
and a manual check of the C packages against NVD, CISA's Known Exploited
Vulnerabilities catalogue (2026.12.08), the Debian and Alpine trackers and
upstream advisories. The recipes apply no security patches.

**Rust lock files** (`ruix lint --cve --cargo-lock`):

| Lock file | Result |
|---|---|
| ruix (`Cargo.lock`) | No vulnerabilities. Warnings for Steel's dependencies: `im-rc`, `sized-chunks` (unsound, RUSTSEC-2026-0255), `bitmaps`, `bincode`, `chrono` (unmaintained) |
| can-you-hear-me `fe5dd18` | None |
| R5 ruix pin (`ruix-crates.scm`, 9efb2b4) | `curve25519-dalek` 4.1.3, `libsqlite3-sys` 0.30.1 (bundled SQLite), `serde_json` 1.0.154, `url` 2.5.8, all fixed in ruix's current lock file. The pin has to move |
| R5 uutils 0.12.0 | `zip` 8.6.0 (path traversal and more) and `lru` are in its lock file but not compiled: ruix builds only `--features echo` (`cargo tree`). `rustix` 1.1.4 (unsound, informational) is compiled |
| rustc 1.98.1's vendored crates (compiler, bootstrap, cargo) | Cargo's `rustls`, `h2`, `rustls-webpki`, `libz-sys`; `serde_json`, `url`, `tar`, `rkyv`, `ruzstd` and others. ruix runs cargo `--offline` on hash-pinned, vendored sources, so none of the network paths run. Fixed by a newer Rust (1.100.1 is current) |

`ruix lint --cve` now reports a GitHub (GHSA) copy of a RustSec advisory
once, under its RUSTSEC ID and classification, so copies of informational
advisories are no longer errors.

**System packages, by priority:**

1. **OpenSSH 9.9p2** (10.6p2 is current). **CVE-2026-123158**, on CISA's
   exploited list: with musl and no PAM, sshd accepts an over-long
   password for an account whose shadow field is `*` when some other
   account has a `$5$`/`$6$`/bcrypt hash. ruix matches the build
   conditions and writes `*` for every account, but writes no `$` hashes
   and every sshd configuration it ships sets `PasswordAuthentication no`,
   so a stock ruix system is not exposed. Setting a password (BusyBox
   `passwd`) with password logins on would be. Several more sshd and
   client CVEs are fixed between 9.9p2 and 10.6p2. 10.x adds
   `sshd-auth`, which the recipe must install.
2. **OpenSSL 3.6.0.** The 3.6 series is out of support; about 60
   advisories are fixed in 3.6.1–3.6.5. ruix builds only static libcrypto
   for OpenSSH and the kernel's `extract-cert`, which use little of what
   they cover. Move to 3.5.10 (LTS) or 4.x.
3. **Linux 6.12.73** (6.12.121 is current). Four kernel CVEs on CISA's
   exploited list are fixed since. Checked against the built
   configuration, CVE-2026-53362 (IPv6) applies; CVE-2026-31431
   (`algif_aead`) and CVE-2026-53266 (ebtables) are not built;
   CVE-2026-46300 (ESP) needs `CAP_NET_ADMIN`, since `USER_NS` is off.
4. **musl 1.2.5**, unpatched: CVE-2025-26519 (iconv out-of-bounds write);
   CVE-2026-107891 (`regcomp` integer overflows, reachable through
   BusyBox's grep, sed and awk); CVE-2026-6042. Every static binary embeds
   it, so the fix (1.2.6 plus the advisory patches) means rebuilding them.
5. **BusyBox 1.37.0** (1.38.0 is current): archive extraction outside the
   target directory (tar, cpio, unzip), escape sequences (tar, netstat),
   udhcpc and passwd/group parsing bugs, among others. httpd, ftpd and
   TLS, where several others are, are not built. Some are fixed only by
   Debian's and Alpine's patches.
6. **zlib 1.3.2**: CVE-2026-85091 in `gz_write`, which OpenSSH does not
   use.
7. **Build tools** (xz 5.6.4, Perl, Python, tar, gzip, patch, gawk): CVEs
   in archive and regex handling. Inputs are hash-pinned, so these matter
   less; update them with the chain.

e2fsprogs, mtools, libcap and Bubblewrap are current with no open CVEs.
coreutils 9.4's `split` CVE does not apply, since only `cp` is used.
Syslinux 6.03 has no CVEs but is unmaintained. The deliberately old
bootstrap tools only ever process pinned inputs, and never ship.

### Security update, 2026-12-09

The audit's fixes, applied together, since musl, OpenSSL, zlib, Perl and
Python feed every later stage (the whole chain from R2's cross compiler
on is rebuilt):

| Package | From | To | Notes |
|---|---|---|---|
| OpenSSH | 9.9p2 | 10.6p2 | CVE-2026-123158 and the other sshd and client fixes. Installs `libexec/sshd-auth`; sshd configurations name it with `SshdAuthPath` |
| OpenSSL | 3.6.0 | 3.5.10 | 3.5 is the LTS series (to 2030); 3.6 is out of support |
| Linux | 6.12.73 | 6.12.121 | Also the API headers in the system musl |
| musl | 1.2.5 | 1.2.6 + patches | Every musl build (the cross and native toolchains, the system musl, Rust's). `musl-1.2.6-security.patch`: ten upstream commits since 1.2.6 (CVE-2026-6042, CVE-2026-107891; strtod, scanf, qsort, DNS, error-string and popen fixes) |
| BusyBox | 1.37.0 | 1.38.0 + patches | `busybox-1.38.0-security.patch`: Debian's eight CVE fixes and three of Alpine's. The configuration enables `FEATURE_PATH_TRAVERSAL_PROTECTION` and keeps TLS out (1.38's new `SSL_SERVER` would pull it in) |
| zlib | 1.3.2 | 1.4 | |
| Build tools | xz 5.6.4, Perl 5.42.0, Python 3.13.9, tar 1.34, gzip 1.13, patch 2.8, gawk 5.3.0 | xz 5.8.5, Perl 5.42.3, Python 3.13.18, tar 1.35, gzip 1.15, patch 2.8.1, gawk 5.4.2 | |
| R5's ruix | 9efb2b4 | 8bc1fb9 | Its lock file has no advisories |

Every new tarball was checked against its upstream signature or published
digest before being pinned. The patches are vendored in
`scheme/lib/bash/` and applied by the build scripts, as Guix keeps its
patches with its recipes.

**Verified (2026-12-10):**
- `chain.yml` (run 48364328519) rebuilt every stage from R2.12 to R6 on
  the update and published the substitutes.
- `reproduce.yml` rebuilt R2.12 from hex0 twice in fresh stores: the
  first recorded the 107 outputs (the 95 `chain.yml` published have the
  same content hashes), the second found all 107 bit-identical.
- `ruix lint --cve scheme/chains/r5.scm`: R5's ruix crates have no
  advisories; uutils' `zip` remains (not compiled).
- The QEMU gates passed on the updated system (TCG; records in
  `docs/security-update-records/`), with the source-built `ruix` and
  `ruix-init` of R5: `test-qemu-boot.sh` (Linux 6.12.121, sshd 10.6p2
  through `sshd-auth`, two generations), `test-qemu-live.sh` (deploy,
  live switch, refusal, the generation's own kernel after a reboot),
  `test-qemu-daemon.sh`, `test-qemu-installer.sh` and
  `test-qemu-homelab.sh` (cyhm rebuilt on the patched musl).

Left as they are: the deliberately old bootstrap tools; GCC 13.4.0 and
binutils 2.43.1 (low-severity, build-time CVEs, and the compiler is the
chain's most expensive step); Rust 1.98.1 (no Rust advisories affect it;
its vendored Cargo crates' network code does not run offline); uutils
0.12.0; Steel's unmaintained `im-rc` and `sized-chunks`, which wait on
Steel.

## Not yet

- **Updaters for non-crate sources**, as Guix's `refresh` has.
- **Importers beyond crates.io.**
- **Test suites for more build systems:** only the GNU build system runs tests so far (Phase 20 adds the others).
- **A second architecture (aarch64):** this needs the bootstrap chain on
  that architecture first.
- **CVE identities for the bootstrap toolchain** (GCC, binutils, Perl,
  ...): build-time only, they are not in a system's closure.

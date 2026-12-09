# Security updates, importers and homelab packages

Roadmap Phase 12. It covers keeping systems patched and growing the
package set.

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
  errors, and the command fails. Sources outside crates.io (GNU and other
  tarballs) have no package identity OSV can match, and are counted as
  unchecked.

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

## Homelab packages: the `ruix-homelab` channel

A private channel holds the homelab's packages. It lives outside this
repository, at `~/Projects/ruix-homelab`, to be pushed to the homelab's
Forgejo.

- **`cyhm-0.1.0`**, can-you-hear-me's dictation service. It is built from
  a pinned commit by the source-built rustc 1.98.1, with all 211 crates
  pinned. The repository is private, so the source is an origin that is
  imported into the building store with its SHA-256 checked, not fetched.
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

## Not yet

- **CVE data for non-crate sources:** the system packages (BusyBox,
  OpenSSL, OpenSSH, zlib, musl, Linux) need CPE matching against NVD.
- **Updaters for non-crate sources**, as Guix's `refresh` has.
- **Importers beyond crates.io.**
- **Automatic grafting of every dependent**, as Guix does across a whole
  closure. Each graft is written explicitly.
- **A second architecture (aarch64):** this needs the bootstrap chain on
  that architecture first.
- **Declarative system definitions.** Phase 12's gates still write system
  manifests from their scripts. The Steel `system`/`service` layer cannot
  yet import channel recipes, resolve `@package:` placeholders or run
  services as other users.

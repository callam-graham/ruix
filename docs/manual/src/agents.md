# Guide for agents: writing packages

This page is for AI agents (and anyone who wants the short version) adding
a package to ruix. It is self-contained: follow it top to bottom. The
longer explanation is [Writing packages](packages.md).
Writing an application meant to run on ruix, rather than packaging
existing software? Read [Building apps for ruix](building-apps.md).

## The task, in one paragraph

A package is a recipe in Steel (a Scheme) that pins the upstream source
archive by SHA-256 and says how to build it. Builds run offline in a
sandbox with GCC 13.4.0 and link dynamically against glibc (libraries are
found through RUNPATHs to store paths). You are done
when the recipe passes, in order, `ruix eval`, `ruix check-recipes`, `ruix
lint` and `ruix build`, and the built program runs.

## Before you start

- **Environment.** Run from the repository root with
  `RUIX_CHANNEL_PATH=ruix=<repository root>` (so `channel:ruix/...`
  imports resolve to your checkout) and `TMPDIR` on a disk with a few GB
  free (`/tmp` may be RAM). Pass `--bwrap <path>` to `ruix build` if
  Bubblewrap is not at `/usr/bin/bwrap`.
- **A store with the toolchain.** Build into a store that already holds
  it, or configure the published substitutes (see Getting started). Never
  use `--no-substitutes` on an empty store: that rebuilds the whole
  bootstrap (days).
- **Time.** On a small machine `ruix check-recipes` takes several minutes
  and a package build several more: use long command timeouts (30 minutes
  or more for builds).

## Rules

1. **Hash what you downloaded.** Download the exact archive, run
   `sha256sum` on it, and put that value in the recipe. Never write a hash
   from memory, from a search result or by analogy. Cross-check: fetch it
   from a second mirror, and verify the project's signature or published
   checksum where there is one; say in a comment what you checked. For
   GNU packages:
   `gpgv --keyring gnu-keyring.gpg foo-1.0.tar.xz.sig foo-1.0.tar.xz`, with
   `gnu-keyring.gpg` and the `.sig` from a GNU mirror
   (`https://mirrors.kernel.org/gnu/`; `ftp.gnu.org` is often slow).
2. **Name packages `<name>-<version>`** (`hello-2.12.2`), and the source by
   its archive file name (`hello-2.12.2.tar.gz`). Names must be unique
   across everything the recipe loads.
3. **Archives must be `.tar`, `.tar.gz` (`.tgz`) or `.tar.xz`.** No
   `.tar.bz2`, `.zip` or `.tar.zst`: pick another format of the same
   release. When several are offered, prefer `.tar.xz`. Use the latest
   stable release unless told otherwise (for GNU packages, list
   `https://mirrors.kernel.org/gnu/<name>/`).
4. **No network in builds.** Everything a build needs is a declared source
   or package. Rust crates and Go modules are pinned with `ruix import
   crates` and `ruix import go-modules`; anything else that downloads (a
   submodule, `npm install`, a test needing the internet) must be changed
   to not do so.
5. **No literal store paths** (`/ruix/store/...`) and no derivation IDs in
   recipes; `ruix check-recipes` rejects them. Refer to packages by name.
6. **Only `https://` URLs**, preferably two or more (mirrors).
7. **Do not edit the bootstrap's recipes** (`scheme/lib/*-x86_64.scm`,
   `scheme/lib/live-bootstrap.scm`, the chains under `scheme/chains/`, and
   their scripts): their outputs are recorded and reproduced bit for bit.
   Add new files instead.
8. **The recipe language is restricted.** Only `define`, `lambda`, `let`,
   `let*`, `letrec`, `if`, `cond`, `when`, `unless`, `and`, `or`, `begin`,
   literals, and list/string/number primitives. No `quote` (`'x`), `set!`,
   macros or file access. Imports must be relative (`"../lib/x.scm"`) or
   `"channel:<name>/<path>"`.
9. **Security identities only from NVD.** Add `(security-identity
   "<name>-<version>" "cpe:2.3:a:<vendor>:<product>:<version>")` only with
   the vendor and product NVD itself uses: look them up with
   `curl -s 'https://services.nvd.nist.gov/rest/json/cpes/2.0?keywordSearch=<name>&resultsPerPage=20'`
   (the `cpeName` fields). If you cannot find it, leave it out.
10. **Top-level names** (`(define foo ...)`) must not repeat a name any
    loaded library defines (`ruix eval` says `foo is already defined in
    <file>`) or a primitive. A short name such as the package's is fine
    when it is free.

## Where to put it

In the ruix repository, for a self-contained package: one file,
`scheme/packages/<name>.scm`, importing `"../lib/build-system.scm"` (or
`python-build-system.scm`, `go-build-system.scm`) and ending with
`(module ...)`. Patches go in `scheme/packages/patches/`, generated crate
and module lists in `scheme/lib/<name>-crates.scm` or
`<name>-go-modules.scm`. (In another channel, import
`"channel:ruix/scheme/lib/build-system.scm"` instead.)

## Choosing the build system

Look at the source's top directory:

| The project has | Use | Worked example |
|---|---|---|
| `configure` (Autoconf) | `gnu-package` (Template A) | `scheme/packages/hello.scm` |
| `CMakeLists.txt` | `cmake-package` | `scheme/packages/json-c.scm` |
| `meson.build` | `meson-package` | `scheme/packages/fribidi.scm` |
| `Cargo.toml` and `Cargo.lock` | `cargo-package` | `scheme/packages/ripgrep.scm` |
| a Rust crate meant as a WebAssembly component (`wasi` or `wit-bindgen` dependency, `cdylib`) | `wasm-component-package` | `scheme/packages/hello-http.scm` |
| `pyproject.toml` or `setup.py` | `python-package` | `scheme/packages/python-idna.scm` |
| `go.mod` and `go.sum` | `go-package` | `scheme/packages/age.scm` |
| only a `Makefile` | `gnu-package` with `(configure-command ":")` | `bzip2-gnu` in `scheme/lib/libraries.scm` |
| anything else | Template B | `scheme/lib/image-tools.scm` |

Every build system runs the project's test suite in the build (`make
check`, `ctest`, `meson test`, `cargo test`, `pytest`, `go test`), and
takes the options `patches`, `prepare-commands`, `post-install-commands`,
`build-environment`, `source-directory` and `without-tests`. Copy the
worked example closest to your package.

## Template A: a GNU-style package (`./configure && make && make install`)

Use this whenever the project builds with `./configure`, `make`, `make
install`. This is the complete, working `scheme/packages/hello.scm`:

```scheme
;; GNU Hello, the worked example of the manual's package guides: a
;; configure && make && make install package. Its test suite (make check)
;; runs in the build.
;;   ruix build scheme/packages/hello.scm --store DIR
;; The hash is of hello-2.12.2.tar.gz as two GNU mirrors served it
;; (mirrors.kernel.org and ftpmirror.gnu.org agreed, 2026-12-11).
(import "../lib/build-system.scm")

(define hello
  (gnu-package "hello-2.12.2" "hello-2.12.2.tar.gz"
               "5a9a996dc292cc24dcf411cee87e92f6aae5b8d13bd9c6819b4c7a9dce0818ab"
               (gnu-mirror "hello/hello-2.12.2.tar.gz")))

(module hello
        (root "hello-2.12.2" "out"))
```

(This is `scheme/packages/hello.scm`, kept identical by a test.) Replace
the name, archive, hash and URLs. `gnu-mirror` gives three GNU
mirrors for a path under `/gnu/`; for other projects write the list:
`(list "https://example.org/foo-1.0.tar.gz" "https://mirror.example.net/foo-1.0.tar.gz")`.
The package's test suite (`make check`) runs in the build, after `make`
and before `make install`: a failing test fails the package. Fix the cause
(often a test that needs the network, a terminal or real users) rather
than turning the tests off; if a suite cannot run in the sandbox at all,
use `(without-tests "<why>")`, which requires a reason.

Options (all optional, after the URLs):

| Option | When |
|---|---|
| `(configure-flags "--disable-foo" ...)` | extra `./configure` arguments |
| `(make-flags "MAKEINFO=true" ...)` | extra `make` arguments; `MAKEINFO=true` when the build tries to run `makeinfo` |
| `(prepare-commands "<shell>")` | edit the source tree before `configure` (e.g. `sed -i`) |
| `(build-inputs "zlib-1.4" "openssl-3.5.10")` | libraries and tools the build needs; their `include/` and `lib/` are added to `CPPFLAGS`/`LDFLAGS` |
| `(build-environment (environment "K" "V"))` | extra environment variables |
| `(source-directory "foo-1.0")` | the archive's top directory, if it is not `<name>-<version>` |
| `(test-target "test")` | the test suite's `make` target, when it is not `check` |
| `(without-tests "needs the network")` | do not run the test suite; the reason is required and recorded |
| `(runs-configure-as-root)` | `configure` says it refuses to run as root |
| `(configure-command "./Configure --prefix=\"${PREFIX}\"")` | the `configure` script is not Autoconf's (zlib, OpenSSL), or `":"` when there is none |
| `(patches foo-fix-patch)` | patches (`patch -p1`), read with `(include-text foo-fix-patch "patches/foo-1.0-fix.patch")` |
| `(post-install-commands "<shell>")` | adjust the installed tree (`"${PREFIX}"`) |

The build has: `make`, `bash`, `sed`, `grep`, `gawk`, coreutils,
findutils, `diffutils`, `patch`, `tar`, `gzip`, `xz`, `bzip2`, `m4`,
`bison`, `flex`, `bc` and `perl` (and CMake, Meson, Ninja and Python for
those build systems). It has no `pkg-config` database for system
libraries, no X11, and no `/usr/bin/env`: interpreter lines
(`#!/usr/bin/env python3`) are rewritten to the store before configuring
and after installing. Programs link dynamically against glibc 2.44;
`(static-musl)` links statically against musl instead (for
self-contained tools). Libraries built against glibc (load them with
`(import "../lib/libraries.scm")` and add `libraries` to the module's
declarations): `zlib-1.4-gnu`, `xz-5.8.5-gnu`, `bzip2-1.0.8-gnu`,
`libffi-3.8.3`, `sqlite-3.55.0`, `openssl-3.5.10-gnu`. `ruix linkage
<recipe>` shows how a built package is linked. A package needing other
libraries needs them packaged first (same template), then listed in
`build-inputs`.

## Templates C-F: CMake, Meson, Rust, Python and Go

**CMake and Meson** take the same arguments and options as `gnu-package`
(Template A), except `make-flags`, `test-target` and `configure-command`;
`configure-flags` are `-D` options:

```scheme
(cmake-package "json-c-0.19" "json-c-0.19.tar.gz" "<sha256>"
               (list "https://.../json-c-0.19.tar.gz")
               (configure-flags "-DBUILD_STATIC_LIBS=OFF"))
(meson-package "fribidi-1.0.18" "fribidi-1.0.18.tar.xz" "<sha256>"
               (list "https://.../fribidi-1.0.18.tar.xz")
               (configure-flags "-Ddocs=false"))
```

**Rust** (`cargo-package`): statically linked against musl. First check
and pin the lock file:

```sh
ruix lint --cve --cargo-lock foo-1.0/Cargo.lock      # must report no vulnerable crates
ruix import crates foo-1.0/Cargo.lock --name foo-crates --origin "foo 1.0" > scheme/lib/foo-crates.scm
```

If `lint` reports a vulnerable crate, move it to a fixed version
(`cargo update -p <crate> --precise <version>` on a copy), import that
lock file, and ship the lock-file change as a patch, as
`scheme/packages/ripgrep.scm` does. Then:
`(cargo-package "foo-1.0" "foo-1.0.tar.gz" "<sha256>" (list "<url>")
foo-crates)` after `(import "../lib/foo-crates.scm")`. Options:
`(cargo-flags "--features" "x")`, `(cargo-test-flags "--workspace")`,
`(cargo-install-paths "crates/foo-cli")`, `(build-inputs "bar-1.0")` for
other packages the build or its tests need, and `(cargo-packages "foo-cli")`
to build and test only some members of a workspace
(`scheme/lib/ruix-web.scm` does both), and `(unpack-in-build)` when the
source tree contains text that looks like store paths (the build then
fails with "output references an unregistered store hash" while
unpacking).

**WebAssembly components** (`wasm-component-package`,
`(import "../lib/wasm-build-system.scm")`): a Rust crate built for
`wasm32-wasip2` by ruix's WebAssembly toolchain (`wasm-toolchain.scm`).
Pin its crates with `ruix import crates` as for Cargo; the components are
installed in `lib/wasm/`, and its tests run under `ruix-wasm`.
`scheme/packages/hello-http.scm` is the example: an HTTP handler
(`wasi:http`), served by `wasm-service-type`. Options are Cargo's above.

**Python** (`python-package`, `(import "../lib/python-bootstrap.scm")`):
name it `python-<name>-<version>`, use the sdist from PyPI (its SHA-256 is
on the project's PyPI page; check your download against it), and name the
build backend from `pyproject.toml`'s `[build-system] requires`:

```scheme
(python-package "python-idna-3.22" "idna-3.22.tar.gz" "<sha256>"
                (pypi-url "idna" "idna-3.22.tar.gz")
                (source-directory "idna-3.22")
                (python-build-inputs python-flit-core-name)   ; the backend
                (python-inputs python-packaging-name)          ; run-time dependencies
                (python-test-inputs python-pytest-name))
```

The module must declare the bootstrap packages too:
`(module (declarations python-bootstrap python-foo) (root ...))`.
Available backends: `python-flit-core-name`, `python-setuptools-name`
(with `python-setuptools-scm-name`), `python-hatchling-name`,
`python-poetry-core-name`; dependencies must be packaged the same way
first. Tests run as `python3 -m pytest` against the installed package;
`(test-command "...")` changes that.

**Go** (`go-package`, `(import "../lib/go-build-system.scm")`): statically
linked, cgo off. Pin the modules first:

```sh
ruix import go-modules foo-1.0/go.sum --name foo-go-modules --origin "foo 1.0" > scheme/lib/foo-go-modules.scm
```

then `(go-package "foo-1.0" "foo-1.0.tar.gz" "<sha256>" (list "<url>")
foo-go-modules (go-packages "./cmd/foo"))`. Options: `(go-packages ...)`
(default `./...`), `(go-test-packages ...)`, `(go-ldflags "-X
main.Version=1.0")`.

## Template B: a custom build script

When the project has no `configure` (plain `Makefile`, CMake-less custom
scripts), write a script of `src_*` functions next to the recipe and use
`system-step`. Model it on `scheme/lib/image-tools.scm` (`mtools`) and
`scheme/lib/bash/mtools-4.0.50.sh`:

- `src_unpack` sets `dirname` to the directory to enter and unpacks from
  `${DISTFILES}`; `src_prepare`, `src_configure`, `src_compile`,
  `src_install` follow. Every function must exist (use `:` for none).
- Install into `${PREFIX}`. Compile with `CC="gcc --sysroot=${MUSL}"` and
  `LDFLAGS=-static`; use `make -j"${RUIX_BUILD_CORES:-1}"`.
- Read the script with `(include-text my-sh "bash/my-1.0.sh")` in the
  library, at top level.

## The validation loop

Run these from the repository root. Fix every error before moving on.

```sh
# 0. Get the source and its hash (rule 1).
curl -fLO https://mirrors.kernel.org/gnu/foo/foo-1.0.tar.gz
sha256sum foo-1.0.tar.gz
tar tf foo-1.0.tar.gz | head -3        # the top directory (source-directory)

# 1. Evaluates?
ruix eval scheme/packages/foo.scm > /dev/null

# 2. The whole tree still evaluates (no name clashes, no store paths).
ruix check-recipes > /dev/null

# 3. Sources are fine (errors must be fixed; notes are fine).
ruix lint scheme/packages/foo.scm

# 4. Build it. Use a store that already holds the toolchain, or the
#    published substitutes (see Getting started); never --no-substitutes.
RUIX_FETCH_RETRY_SECONDS= ruix build scheme/packages/foo.scm --store <store>

# 5. It works: run the program from the printed output path.
<store>/store/<hash>-foo-1.0-out/bin/foo --version
```

- `ruix build` prints **logical** paths, `/ruix/store/<hash>-foo-1.0-out`;
  the files are at `<store>/store/<hash>-foo-1.0-out`. `ruix log`
  accepts the printed path.
- See which tests passed, failed or were skipped with `ruix log <output
  path> --store <store>` (the test suite's output follows `ruix: running
  the test suite`). Skipped tests are fine; failures fail the build.
- `ruix lint` reports on the whole source closure: notes about the
  toolchain's sources (`a single URL (no mirror)`) are expected and not
  yours to fix. Only errors, and notes about your own source, matter.

`RUIX_FETCH_RETRY_SECONDS=` (empty) turns off the download retries (10 s,
60 s, 300 s), so a wrong hash fails at once. On a failed build, read the
log: `ruix log <derivation ID or output path> --store <store>`; the error
message names the derivation.

## Errors and fixes

| Message | Cause | Fix |
|---|---|---|
| `seed hash mismatch: expected X, got Y` | the recipe's hash is not the archive's | re-download and re-hash (rule 1); never just paste `Y` without checking why |
| `unsupported archive format; use a .tar, .tar.gz or .tar.xz release` | rule 3 | use another archive of the release |
| `unbound or unsupported identifier foo` | a typo, a missing import, or a primitive the language lacks | check spelling; import the library defining it; rewrite without it |
| `unsupported form quote` | `'x` or `(quote x)` | use strings and `(list ...)` |
| `X is already defined in <file>` | your top-level name clashes with a library's | rename yours |
| `missing package: foo-1.0` | a root or input names an undeclared package | declare it, or fix the name |
| `expected a relative .scm path` | an absolute import | use `"../lib/..."` or `"channel:ruix/scheme/lib/..."` |
| `configure: error: C compiler cannot create executables` | usually a bad `CC`/`LDFLAGS` in Template B | use the compiler settings above |
| `configure: error: you should not run configure as root` | builds run as uid 0 in their namespace | `(runs-configure-as-root)` |
| `makeinfo: command not found` / `help2man: not found` | the build regenerates documentation | `(make-flags "MAKEINFO=true")`, or `(prepare-commands "touch doc/*.info")` |
| `cannot find -lfoo` or `foo.h: No such file` | a missing library | package it, add it to `build-inputs` |
| `undefined reference to` (static link) | link order or a missing static library | add the library to `build-inputs`; pass `LIBS=...` in `configure-flags` |
| `no output for 3600s` | the build hung (often waiting for input or network) | find the step in `ruix log`; make it non-interactive and offline |
| `<tool>: command not found` in a test | the test uses a tool ruix lacks (`xxd`, `git`) | patch the test to use what the build has (`scheme/packages/patches/json-c-0.19-no-xxd.patch`) |
| `ruix lint --cve --cargo-lock`: `RUSTSEC-...` | a vulnerable crate in `Cargo.lock` | move it to a fixed version and patch the lock file (Template D) |
| `verifying ...: checksum mismatch` (Go) | the module list does not match `go.sum` | re-run `ruix import go-modules` on the same `go.sum` |
| `No module named <backend>` (Python) | the build backend is not in `python-build-inputs` | add the backend `pyproject.toml` names |
| `FAIL: ...` then `phase build failed` | a test failed | read the test's log; if it is the sandbox (network, `/etc/passwd` users, a terminal), disable that one test in `prepare-commands`; `(without-tests "<why>")` only if the whole suite cannot run |

## Before you finish

- [ ] The hash comes from your own download, cross-checked, and a comment
      says how.
- [ ] `ruix eval`, `ruix check-recipes` and `ruix lint` pass.
- [ ] `ruix build` succeeds and the program runs from its output.
- [ ] The test suite ran in the build and passed (or `without-tests`
      gives a real reason).
- [ ] No bootstrap recipe was edited; only new files were added.

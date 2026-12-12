# Writing packages

A package recipe is a few lines of Steel: the source, pinned by its
SHA-256, and how to build it. This chapter walks through the common case,
then the general one. [Guide for agents](agents.md) is the same material
as rules and checklists.

## Where recipes go

- In the ruix channel: a library `scheme/lib/<name>.scm` declaring the
  package, or for a small one an entry module `scheme/packages/<name>.scm`
  that declares it and roots it. `ruix check-recipes` evaluates both.
- In a channel of your own: the same layout, importing ruix's libraries as
  `channel:ruix/scheme/lib/...` (see [Channels](channels.md)). While you
  work on a checkout, `RUIX_CHANNEL_PATH=ruix=<checkout>` points
  `channel:ruix` at it.

Imports are relative to the importing file, or `channel:<name>/<path>`;
absolute paths are refused.

## A GNU package

Most packages are `./configure && make && make install`. Here is GNU
Hello, `scheme/packages/hello.scm`:

```scheme
{{#include ../../../scheme/packages/hello.scm}}
```

- `gnu-package` (`scheme/lib/build-system.scm`) takes the package name
  (`<name>-<version>`), the archive's file name, its SHA-256 and its URLs
  (`gnu-mirror` lists three GNU mirrors; give a list of your own
  otherwise). The archive must be `.tar`, `.tar.gz` or `.tar.xz`.
- The test suite (`make check`) runs in the build, between `make` and
  `make install`, as Guix's check phase does: a failing test fails the
  package. `(without-tests "<why>")` turns it off, with a required reason.
- `module` lists the declarations and the **roots**: the outputs to build.

Build it:

```sh
ruix build scheme/packages/hello.scm --store ~/ruix-store
```

The program is linked dynamically against glibc 2.44, as Guix's packages
are: every library it loads is found through RUNPATHs naming store paths,
so the output needs exactly its run-time closure (`ruix closure`) and
nothing from `/lib`. After installation, `shrink-runpath` drops every
RUNPATH directory a file loads nothing from, so a C program's closure is
itself and glibc (a C++ program's also includes GCC, for `libstdc++`). `(static-musl)` builds it statically against musl
instead. `ruix linkage scheme/packages/hello.scm` reports which it is.

### Getting the hash

Download the archive yourself and hash it; never take a hash from memory
or a third party:

```sh
curl -LO https://mirrors.kernel.org/gnu/hello/hello-2.12.2.tar.gz
sha256sum hello-2.12.2.tar.gz
```

Check it against the project's own checksum or signature where there is
one, or at least against a second mirror. ruix refuses an archive whose
hash differs, so a wrong hash fails the build rather than producing it.

### Options

| Option | Use |
|---|---|
| `(configure-flags "--without-x" ...)` | further `./configure` arguments |
| `(make-flags "MAKEINFO=true" ...)` | further arguments to both `make` runs (here: skip rebuilding Info manuals) |
| `(prepare-commands "sed -i 's/a/b/' Makefile.in")` | shell commands run in the source tree before `configure` |
| `(build-inputs "zlib-1.4" ...)` | packages to build against: on `PATH`, and their `include/` and `lib/` in `CPPFLAGS`/`LDFLAGS` |
| `(build-environment (environment "K" "V") ...)` | more environment variables |
| `(source-directory "hello-2.12.2")` | the archive's top directory, when it differs from the package name |
| `(test-target "test")` | the test suite's `make` target, when it is not `check` |
| `(without-tests "needs the network")` | do not run the test suite (the reason is required) |
| `(runs-configure-as-root)` | builds run as uid 0 in their namespace; some `configure` scripts need this to agree |
| `(static-musl)` | link statically against musl (R2.12's GCC) instead of dynamically against glibc |

Libraries available to build against include `zlib-1.4` and
`openssl-3.5.10` (static `libz.a`, `libcrypto.a`, `libssl.a`).

## A package with its own build script

For anything else, write the build as a Bash script of `src_*` functions,
as `scheme/lib/image-tools.scm` does for mtools:

```scheme
(include-text mtools-4.0.50-sh "bash/mtools-4.0.50.sh")

(define mtools
  (declarations
   (source "mtools-4.0.50.tar.gz" "7f078acc..."
           (list "https://mirrors.kernel.org/gnu/mtools/mtools-4.0.50.tar.gz") "source")
   (system-step "mtools-4.0.50" mtools-4.0.50-sh (list "mtools-4.0.50.tar.gz") "" "" (list)
                (list system-musl)
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                (list))))
```

```bash
src_unpack() {
    dirname=mtools-4.0.50          # the directory the build enters next
    gzip -dc "${DISTFILES}/mtools-4.0.50.tar.gz" | tar --no-same-owner -xf -
}
src_prepare() { :; }
src_configure() {
    CC="gcc --sysroot=${MUSL}" CFLAGS="-O2" LDFLAGS="-static" ./configure \
        --prefix="${PREFIX}" --build=x86_64-unknown-linux-musl
}
src_compile() { make -j"${RUIX_BUILD_CORES:-1}" mtools; }
src_install() { mkdir -p "${PREFIX}/bin"; cp mtools "${PREFIX}/bin/"; }
```

`system-step`'s arguments are: the name, the script, the archives (seed
names, linked into `${DISTFILES}`), an unpacked-source package and its
directory (or `""`), extra files (`(generated-file "step/fix.patch"
fix-patch)` puts a patch next to the script, as `${base_dir}/fix.patch`),
extra tool packages, environment variables and mounts. In the build:

| Variable | |
|---|---|
| `PREFIX` | the output directory: install here |
| `DISTFILES` | the archives |
| `base_dir` | the step directory (patches and files you added) |
| `CC`, `CXX`, `CFLAGS` | GCC 13.4.0: here R2.12's, static against musl (`gnu-package` uses the glibc GCC unless `(static-musl)`) |
| `RUIX_BUILD_CORES` | the cores to use (`make -j"${RUIX_BUILD_CORES:-1}"`) |
| `PATH` | the declared tools only (coreutils, sed, grep, make, perl, ...) |

`@input:<package>` in an environment value or argument is the input's
store path; `@output:out` is the output's.

## Rust packages

Rust programs are built by the source-built `rustc` and `cargo` 1.98.1
with every crate pinned: `ruix import crates <Cargo.lock> --name <name>`
writes a library of `(name version sha256)` for each crate, and the
build vendors them offline. `scheme/lib/cyhm.scm` is the example to copy.
Check the lock file first with `ruix lint --cve --cargo-lock Cargo.lock`.

## Checking a recipe

```sh
ruix eval scheme/packages/foo.scm > /dev/null   # evaluates?
ruix check-recipes                               # the whole tree still evaluates
ruix lint scheme/packages/foo.scm                # sources: https, mirrors
ruix build scheme/packages/foo.scm --store ~/ruix-store
ruix log <store path>                            # a failed build's log
ruix build scheme/packages/foo.scm --store ~/ruix-store --check   # reproducible?
```

To make `ruix lint --cve` check a package against NIST's vulnerability
database, give it NVD's name for it: `(security-identity "foo-1.2"
"cpe:2.3:a:<vendor>:<product>:1.2")`, with the vendor and product NVD
uses (search NVD's CPE dictionary).

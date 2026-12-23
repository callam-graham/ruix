;; Build systems for new packages (Phases 18-21), after Guix's: one form
;; per kind of build, each running the package's test suite in the build
;; (a failing test fails the package, as Guix's check phase does).
;;
;;   gnu-package    ./configure, make, make check, make install
;;   cmake-package  cmake, make, ctest, cmake --install
;;   meson-package  meson setup, meson compile, meson test, meson install
;;   cargo-package  cargo build, cargo test, cargo install (Rust)
;;
;; Python and Go packages have their own libraries (python-build-system.scm,
;; go-build-system.scm). C and C++ are built by the glibc GCC (glibc.scm)
;; and linked dynamically against glibc, as Guix's packages are: every
;; library is found through RUNPATHs to store paths, trimmed after
;; installation to the directories each file loads from (shrink-runpath),
;; with GCC's own libraries taken from gcc-libs (glibc-finish.sh).
;; `(static-musl)` builds with R2.12's GCC, statically against musl,
;; instead. Rust is linked statically against musl, or with `(link-against-glibc)` dynamically against glibc. `ruix linkage` reports
;; how an output is linked.
;;
;;   (import "channel:ruix/scheme/lib/build-system.scm")
;;   (define hello
;;     (gnu-package "hello-2.12.2" "hello-2.12.2.tar.gz"
;;                  "5a9a996dc292cc24dcf411cee87e92f6aae5b8d13bd9c6819b4c7a9dce0818ab"
;;                  (gnu-mirror "hello/hello-2.12.2.tar.gz")))
;;
;; Options, after the URLs (cargo-package: after the crate list):
;;   (patches text ...)                    patches (include-text) applied with
;;                                         patch -p1 in the source tree, in order
;;   (prepare-commands "sed -i ... Makefile.in")  shell run before configuring
;;   (post-install-commands "...")         shell run after installing (in the
;;                                         installed tree: "${PREFIX}")
;;   (build-inputs "zlib-1.4" ...)         more packages: on PATH, and their
;;                                         include/ and lib/ in CPPFLAGS/LDFLAGS;
;;                                         with pkgconf among them, pkg-config
;;                                         finds their .pc files
;;   (build-environment (environment "K" "V") ...)
;;   (source-directory "hello-2.12.2")     the archive's top directory
;;                                         (default: the package name)
;;   (without-tests "reason")              do not run the test suite; the
;;                                         reason is required (tests that
;;                                         need the network, say)
;;   (configure-flags "--without-x" ...)   further configure arguments: ./configure,
;;                                         cmake (-D...) or meson setup (-D...)
;;   (static-musl)                         link statically against musl
;; gnu-package only:
;;   (make-flags "MAKEINFO=true" ...)      further arguments to every make run
;;   (test-target "test")                  the test suite's make target ("check")
;;   (runs-configure-as-root)              FORCE_UNSAFE_CONFIGURE=1 (coreutils, tar)
;;   (configure-command "./Configure --prefix=\"${PREFIX}\" ...")  shell run
;;                                         instead of ./configure, for packages
;;                                         whose configure is not Autoconf's
;; cargo-package only:
;;   (cargo-flags "--features" "pcre2")    further arguments to cargo build,
;;                                         test and install
;;   (cargo-test-flags "--workspace")      further arguments to cargo test
;;   (cargo-install-paths "crates/x" ...)  the packages to install (default ".")
;;   (build-inputs "x-1.0" ...)            more packages, for the build and its
;;                                         tests ("@input:x-1.0" in build-environment)
;;   (cargo-packages "x" ...)              workspace members to build and test
;;                                         (default: the workspace's default members)
;;   (unpack-in-build)                     unpack the archive in the build, not into
;;                                         the store first (sources naming store paths)
;;   (link-against-glibc)                  link dynamically against glibc (the
;;                                         default is static musl): for programs
;;                                         that load glibc libraries; pkgconf in
;;                                         build-inputs answers pkg-config
;;   (extra-archives (list "x.tar.gz" "<sha256>" (list "<url>")) ...)
;;                                         further pinned archives in DISTFILES
;;                                         (a Git dependency's archive, say,
;;                                         unpacked by prepare-commands)
;;   (crate-patches text ...)              patches to vendored crates, applied with
;;                                         patch -p1 in the vendor directory, whose
;;                                         entries are <name>-<version>/
;;
;; The archive must be .tar, .tar.gz or .tar.xz (the orchestrator's
;; unpacker); C packages may also use .tar.bz2, unpacked in the build.

(import "tools-x86_64.scm")
(import "system-x86_64.scm")
(import "glibc.scm")
(import "rust-bootstrap.scm")
(import "ruix-self.scm")
(import "python-cmake.scm")
(import "meson-ninja.scm")

(include-text build-common-sh "bash/build-common.sh")
(include-text glibc-finish-sh "bash/glibc-finish.sh")
(include-text gnu-build-sh "bash/gnu-build.sh")
(include-text cmake-build-sh "bash/cmake-build.sh")
(include-text meson-build-sh "bash/meson-build.sh")
(include-text cargo-build-sh "bash/cargo-build.sh")
(include-text cargo-glibc-sh "bash/cargo-glibc.sh")

(define (patches . texts) (%option "patches" texts))
(define (configure-flags . flags) (%option "configure-flags" flags))
(define (make-flags . flags) (%option "make-flags" flags))
(define (prepare-commands text) (%option "prepare" (string-field "prepare commands" text)))
(define (post-install-commands text)
  (%option "post-install" (string-field "post-install commands" text)))
(define (build-inputs . packages) (%option "build-inputs" packages))
(define (build-environment . records) (%option "build-environment" records))
(define (source-directory dir) (%option "source-directory" (string-field "source directory" dir)))
(define (test-target target) (%option "test-target" (string-field "test target" target)))
(define (without-tests reason)
  (if (equal? (string-field "reason for not running the tests" reason) "")
      (error "without-tests needs a reason")
      (%option "without-tests" reason)))
(define (runs-configure-as-root) (%option "as-root" 1))
(define (static-musl) (%option "static-musl" 1))
(define (configure-command text) (%option "configure-command" (string-field "configure command" text)))
(define (cargo-flags . flags) (%option "cargo-flags" flags))
(define (cargo-test-flags . flags) (%option "cargo-test-flags" flags))
(define (cargo-install-paths . paths) (%option "cargo-install-paths" paths))
(define (cargo-packages . names) (%option "cargo-packages" names))
(define (unpack-in-build) (%option "unpack-in-build" 1))
(define (crate-patches . texts) (%option "crate-patches" texts))
(define (link-against-glibc) (%option "link-against-glibc" 1))
(define (extra-archives . archives) (%option "extra-archives" archives))

;; The options each build system accepts, so a misplaced one is an error
;; rather than silently ignored.
(define %common-options
  (list "patches" "prepare" "post-install" "build-inputs" "build-environment" "source-directory"
        "without-tests" "configure-flags" "static-musl"))
(define (%check-options who opts allowed)
  (map (lambda (o)
         (if (member (cadr o) allowed)
             o
             (error (string-append who ": option " (cadr o) " does not apply here"))))
       opts))

(define (%ends-with text suffix)
  (let ((n (string-length text)) (m (string-length suffix)))
    (and (>= n m) (equal? (substring text (- n m) n) suffix))))

;; The unpacker's format for an archive name.
(define (%archive-kind archive)
  (cond ((%ends-with archive ".tar.gz") "tar.gz")
        ((%ends-with archive ".tgz") "tar.gz")
        ((%ends-with archive ".tar.xz") "tar.xz")
        ((%ends-with archive ".tar") "tar")
        (else (error (string-append archive
                                    ": unsupported archive format; use a .tar, .tar.gz or .tar.xz release")))))

(define (%flags items) (string-join items " "))

;; Search paths for the build inputs.
(define (%input-paths inputs subdir flag)
  (%flags (map (lambda (p) (string-append flag "@input:" p "/" subdir)) inputs)))

;; Patches as step/patches/NN.patch, applied in order by build-common.sh.
(define (%patch-files texts)
  (let loop ((rest texts) (n 1) (acc (list)))
    (if (null? rest)
        (reverse acc)
        (loop (cdr rest) (+ n 1)
              (cons (generated-file (string-append "step/patches/" (if (< n 10) "0" "")
                                                   (number->string n) ".patch")
                                    (car rest))
                    acc)))))

;; One package: the pinned source, unpacked by the orchestrator, and the
;; build step running `script` under bash 5.2. `archives` are further
;; pinned files linked into DISTFILES (crates, say); `files` are generated
;; files of the step directory (%patch-files).
(define (%build-step name archive sha256 urls dir script tools env archives files mounts)
  (declarations
   (source archive sha256 urls "source")
   (unpack (string-append name "-source") ruix-system archive (%archive-kind archive))
   (live-bootstrap-shell-step
    "bash-5.2.15" name "" "ruix.sh" archives
    (cons (generated-file "step/ruix.sh" script) files)
    (append tools x86-base-tools)
    ;; RUIX_SANDBOX_ETC: the build sees a minimal /etc/passwd, /etc/group
    ;; and /etc/hosts (the build user, localhost), as Guix's builds do.
    (append (list (environment "SRC_DIR" dir) (environment "RUIX_SANDBOX_ETC" "1")) env)
    (list (list "src-tree" (string-append name "-source")))
    (list (copy-tree "src-tree" dir (string-append "src/" dir) "writable"))
    mounts)))

;; As %build-step, but the archive is unpacked inside the build rather
;; than into a store output first (`(unpack-in-build)`): for sources that
;; hold text looking like store paths (ruix's own repository, whose records
;; name store paths), which an unpacked tree in the store may not.
(define %unpack-in-build-sh
  "
src_unpack() {
    dirname=\"${SRC_DIR}\"
    case \"${SRC_ARCHIVE}\" in
    *.tar.gz|*.tgz) gzip -dc ;;
    *.tar.xz) xz -dc ;;
    *.tar.bz2) bzip2 -dc ;;
    *) cat ;;
    esac < \"${DISTFILES}/${SRC_ARCHIVE}\" | tar --no-same-owner -xf -
}
")
(define (%build-step-in-place name archive sha256 urls dir script tools env archives files mounts)
  (declarations
   (source archive sha256 urls "source")
   (live-bootstrap-shell-step
    "bash-5.2.15" name "" "ruix.sh" (cons archive archives)
    (cons (generated-file "step/ruix.sh" (string-append script %unpack-in-build-sh)) files)
    (append tools x86-base-tools)
    (append (list (environment "SRC_DIR" dir) (environment "RUIX_SANDBOX_ETC" "1")
                  (environment "SRC_ARCHIVE" archive))
            env)
    (list) (list) mounts)))

;; The compiler settings: the glibc GCC, or R2.12's static musl GCC.
(define (%compiler-env static)
  (if static
      (append (list (environment "TRIPLET" "x86_64-unknown-linux-musl")) x86-cc-env)
      (append depstyle-env
              (list (environment "TRIPLET" "x86_64-unknown-linux-gnu")
                    (environment "CC" "x86_64-unknown-linux-gnu-gcc")
                    (environment "CXX" "x86_64-unknown-linux-gnu-g++")
                    (environment "CFLAGS" "-O2")
                    (environment "CXXFLAGS" "-O2")))))

;; The directories a dynamically linked output may load libraries from:
;; its own lib, glibc's, GCC's (libstdc++, libgcc_s) and the inputs'.
(define (%runpath inputs)
  (string-join (append (list "@output:out/lib"
                             (string-append "@input:" glibc-package "/lib")
                             (string-append "@input:" gnu-gcc "/x86_64-unknown-linux-gnu/lib64"))
                       (map (lambda (p) (string-append "@input:" p "/lib")) inputs))
               ":"))

;; What glibc-finish.sh needs: GCC's libraries, in the compiler and alone.
(define %glibc-finish-env
  (list (environment "GNU_GCC_LIBS" gnu-gcc-lib64)
        (environment "GCC_LIBS" (string-append "@input:" gcc-libs-package "/lib"))))

;; pkg-config (Phase 27): when pkgconf is a build input, it answers for
;; the inputs' lib/pkgconfig and share/pkgconfig. A library's .pc file may
;; name others (Requires), which must be build inputs as well.
(define pkgconf-package-name "pkgconf-3.0.11")
;; Recipes in other files, named here for the build systems' use:
;; rust-glibc.scm's rustc on glibc and llvm.scm's LLVM (libclang).
(define rustc-gnu-package-name "rustc-1.98.1-gnu")
(define llvm-package-name "llvm-23.1.8")
(define (%pkg-config-env inputs)
  (if (member pkgconf-package-name inputs)
      (list (environment "PKG_CONFIG" "pkg-config")
            (environment "PKG_CONFIG_PATH"
                         (string-join
                          (apply append
                                 (map (lambda (p)
                                        (list (string-append "@input:" p "/lib/pkgconfig")
                                              (string-append "@input:" p "/share/pkgconfig")))
                                      inputs))
                          ":")))
      (list)))

;; Settings shared by the C and C++ build systems (gnu, cmake, meson).
(define (%c-package who name archive sha256 urls options script allowed extra-env extra-tools)
  (let* ((opts (%check-options who (%options who options) (append %common-options allowed)))
         (inputs (%get opts "build-inputs" (list)))
         (static (equal? (%get opts "static-musl" 0) 1))
         (env (append
               (list (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
                     (environment "CONFIGURE_FLAGS" (%flags (%get opts "configure-flags" (list))))
                     (environment "PREPARE" (%get opts "prepare" ""))
                     (environment "POST_INSTALL" (%get opts "post-install" ""))
                     (environment "CPPFLAGS" (%input-paths inputs "include" "-I"))
                     (environment "LDFLAGS"
                                  (if static
                                      (%input-paths inputs "lib" "-L")
                                      ;; Dynamic: libraries found at run time by store path.
                                      (string-append (%input-paths inputs "lib" "-L") " "
                                                     (%input-paths inputs "lib" "-Wl,-rpath,")
                                                     " -Wl,-rpath,@output:out/lib"
                                                     ;; The glibc linker is configured as a
                                                     ;; cross linker: it finds the libraries
                                                     ;; libraries need only by -rpath-link.
                                                     (if (member pkgconf-package-name inputs)
                                                         (string-append " " (%input-paths inputs "lib" "-Wl,-rpath-link,")
                                                                        ;; libstdc++, which C++
                                                                        ;; libraries need.
                                                                        " -Wl,-rpath-link,@input:" gnu-gcc
                                                                        "/x86_64-unknown-linux-gnu/lib64")
                                                         ""))))
                     (environment "RUNPATH" (if static "" (%runpath inputs))))
               (if static (list) %glibc-finish-env)
               (%pkg-config-env inputs)
               (%compiler-env static)
               (extra-env opts)
               (%get opts "build-environment" (list))))
         ;; The step adds R2.12's compiler and the base tools itself.
         (defaults (append (list "perl-5.42.3" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2") x86-new-tools))
         (compilers (if static (list) (list gnu-gcc glibc-package gcc-libs-package "shrink-runpath")))
         (tools (append compilers extra-tools inputs
                        (filter (lambda (t) (not (member t inputs))) defaults))))
    (declarations
     glibc-toolchain
     ;; The orchestrator's unpacker has no bzip2: such archives are
     ;; unpacked in the build.
     ((if (%ends-with archive ".tar.bz2") %build-step-in-place %build-step)
                  name archive sha256 urls (%get opts "source-directory" name)
                  (string-append build-common-sh (if static "" glibc-finish-sh) script) tools env (list)
                  (%patch-files (%get opts "patches" (list))) (list)))))

(define (gnu-package name archive sha256 urls . options)
  (%c-package (string-append "gnu-package " name) name archive sha256 urls options gnu-build-sh
              (list "make-flags" "test-target" "as-root" "configure-command")
              (lambda (opts)
                (append
                 (list (environment "TEST_TARGET" (%get opts "test-target" "check"))
                       (environment "MAKE_FLAGS" (%flags (%get opts "make-flags" (list))))
                       (environment "CONFIGURE_COMMAND" (%get opts "configure-command" "")))
                 (if (equal? (%get opts "as-root" 0) 1) (list run-as-root-env) (list))))
              (list)))

(define (cmake-package name archive sha256 urls . options)
  (declarations
   python-cmake
   (%c-package (string-append "cmake-package " name) name archive sha256 urls options cmake-build-sh
               (list) (lambda (opts) (list)) (list "cmake-3.31.10"))))

(define (meson-package name archive sha256 urls . options)
  (declarations
   meson-ninja
   (%c-package (string-append "meson-package " name) name archive sha256 urls options meson-build-sh
               (list) (lambda (opts) (list))
               (list meson-package-name ninja-package-name "python-3.13.18"))))

;; A Rust package built by the source-built rustc and cargo 1.98.1,
;; statically linked against musl. `crates` is the list `ruix import
;; crates` writes from the package's Cargo.lock; every crate is pinned by
;; its crates.io checksum and vendored offline.
;; Crate patches as step/crate-patches/NN.patch. Applying them is added
;; to the script only when there are some, so other packages' builds are
;; unchanged: cargo_vendor is wrapped (the crates' checksum files list no
;; files, so patched crates still vendor).
(define (%crate-patch-files texts)
  (let loop ((rest texts) (n 1) (acc (list)))
    (if (null? rest)
        (reverse acc)
        (loop (cdr rest) (+ n 1)
              (cons (generated-file (string-append "step/crate-patches/" (if (< n 10) "0" "")
                                                   (number->string n) ".patch")
                                    (car rest))
                    acc)))))
(define %crate-patches-sh
  "
eval \"$(declare -f cargo_vendor | sed '1s/^cargo_vendor/cargo_vendor_unpatched/')\"
cargo_vendor() {
    cargo_vendor_unpatched
    for p in \"${base_dir}\"/crate-patches/*.patch; do
        echo \"ruix: applying crate patch $(basename \"${p}\")\"
        patch -d \"${vendor}\" -p1 --no-backup-if-mismatch -i \"${p}\"
    done
}
")

;; bindgen (Rust bindings generated from C headers by build scripts) in
;; glibc builds with LLVM among the inputs: libclang, glibc's headers and
;; the inputs'.
(define (%bindgen-env inputs)
  (if (member llvm-package-name inputs)
      (list (environment "LIBCLANG_PATH" (string-append "@input:" llvm-package-name "/lib"))
            (environment "BINDGEN_EXTRA_CLANG_ARGS"
                         (string-append "-isystem @input:" glibc-package "/include "
                                        (%input-paths inputs "include" "-I"))))
      (list)))

(define (cargo-package name archive sha256 urls crates . options)
  (let* ((who (string-append "cargo-package " name))
         (opts (%check-options who (%options who options)
                               (list "patches" "prepare" "post-install" "build-environment" "source-directory"
                                     "without-tests" "build-inputs" "cargo-flags" "cargo-test-flags"
                                     "cargo-install-paths" "cargo-packages" "unpack-in-build"
                                     "crate-patches" "link-against-glibc" "extra-archives")))
         (crate-patch-texts (%get opts "crate-patches" (list)))
         (inputs (%get opts "build-inputs" (list)))
         (glibc (equal? (%get opts "link-against-glibc" 0) 1))
         (extras (%get opts "extra-archives" (list))))
    (declarations
     rust-bootstrap
     ;; rustc-1.98.1-gnu is declared by rust-glibc.scm, which the recipe
     ;; imports.
     (if glibc glibc-toolchain (declarations))
     (apply declarations (map crate-source crates))
     (apply declarations (map (lambda (a) (source (car a) (cadr a) (caddr a) "source")) extras))
     ((if (equal? (%get opts "unpack-in-build" 0) 1) %build-step-in-place %build-step)
                  name archive sha256 urls (%get opts "source-directory" name)
                  (string-append cargo-musl-sh (if glibc cargo-glibc-sh "") build-common-sh
                                 (if glibc glibc-finish-sh "") cargo-build-sh
                                 (if (null? crate-patch-texts) "" %crate-patches-sh))
                  (append (list system-musl (if glibc rustc-gnu-package-name "rustc-1.98.1")
                                "gcc-13.4.0-shared")
                          (if glibc (list gnu-gcc glibc-package gcc-libs-package "shrink-runpath") (list))
                          x86-new-tools inputs)
                  (append
                   (if glibc
                       (append (list (environment "GNU_GCC" (string-append "@input:" gnu-gcc))
                                     (environment "GLIBC" (string-append "@input:" glibc-package))
                                     (environment "RUNPATH" (%runpath inputs))
                                     ;; Libraries crates link without pkg-config
                                     ;; (cargo-glibc.sh passes them by -L).
                                     (environment "LIBRARY_PATH"
                                                  (string-join (map (lambda (p) (string-append "@input:" p "/lib"))
                                                                    inputs)
                                                               ":")))
                               %glibc-finish-env
                               (%pkg-config-env inputs)
                               (%bindgen-env inputs))
                       (list))
                   (list (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
                         (environment "PREPARE" (%get opts "prepare" ""))
                         (environment "POST_INSTALL" (%get opts "post-install" ""))
                         (environment "CARGO_FLAGS" (%flags (%get opts "cargo-flags" (list))))
                         (environment "CARGO_TEST_FLAGS" (%flags (%get opts "cargo-test-flags" (list))))
                         (environment "CARGO_INSTALL_PATHS"
                                      (%flags (%get opts "cargo-install-paths" (list "."))))
                         (environment "CARGO_PACKAGES" (%flags (%get opts "cargo-packages" (list))))
                         (environment "TRIPLET" (if glibc "x86_64-unknown-linux-gnu"
                                                    "x86_64-unknown-linux-musl"))
                         (environment "RUST" (string-append "@input:"
                                                            (if glibc rustc-gnu-package-name "rustc-1.98.1")))
                         (environment "GCC" "@input:gcc-13.4.0-shared")
                         (environment "MUSL" (string-append "@input:" system-musl)))
                   (%get opts "build-environment" (list)))
                  (append (map crate-file crates) (map car extras))
                  (append (%patch-files (%get opts "patches" (list)))
                          (%crate-patch-files crate-patch-texts))
                  system-musl-mounts))))

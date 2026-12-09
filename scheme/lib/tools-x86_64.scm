;; Phase 7 R2.12, step 1: current build tools for x86_64, built by the
;; native GCC 13.4.0 from release tarballs.
;;
;; The i686 bootstrap tools (make 3.82, bash 2.05b, coreutils 5.0, sed 4.0.9,
;; grep 2.4, gawk 3.0.4 ...) are enough to configure these packages, not to
;; build BusyBox, OpenSSH or Linux. Each package here is configured and built
;; by those tools plus GNU make 4.4.1, and linked statically against the
;; static-only musl (scheme/lib/bash/gnu-x86_64.sh). Packages that need
;; other new tools (bison needs m4, ...) list them. `x86-tools` is the
;; resulting tool set, newest first, for later libraries.
;;
;; Versions follow live-bootstrap's steps where it builds from a release
;; tarball (gzip, diffutils, m4, bison, flex, xz, bc, tar, sed, grep, gawk,
;; patch, bash, perl), so the hashes match its pins; make 4.4.1, coreutils
;; 9.4 and findutils 4.10.0 were checked against their GNU signatures.
;; Built in parallel-independent steps: each needs only the base tools and
;; make 4.4.1, so fixing one doesn't rebuild the others.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "cross-x86_64.scm")

(include-text gnu-x86_64-sh "bash/gnu-x86_64.sh")
(include-text bzip2-x86_64-sh "bash/bzip2-x86_64.sh")

;; The compiler: GCC 13.4.0 with the native binutils. CC names the
;; static-only musl as its sysroot, so every program is static.
(define x86-static-musl "musl-1.2.6-x86_64-static")
(define x86-compiler (list "gcc-13.4.0" "binutils-2.43.1" x86-static-musl))
(define x86-cc-env
  (append
   depstyle-env
   (list (environment "CC" (string-append "gcc --sysroot=@input:" x86-static-musl))
         (environment "CXX" (string-append "g++ --sysroot=@input:" x86-static-musl))
         (environment "CFLAGS" "-O2")
         (environment "CXXFLAGS" "-O2"))))

;; The i686 utilities that configure scripts and makefiles need, without
;; the earlier compilers and C libraries.
(define x86-old-tools
  (filter (lambda (tool)
            (not (member tool (list "gcc-4.0.4-boot" "binutils-2.30" "musl-1.1.24-as" "musl-1.1.24"
                                    "tcc-0.9.27-musl" "tcc-0.9.27" "mes-x86"))))
          gcc-boot-tools))
(define x86-base-tools (append x86-compiler x86-old-tools))

;; One package: `archive` is a pinned source (declared with it) unpacked
;; by the orchestrator to `dir`; `script` is the step script (usually
;; gnu-x86_64-sh); `tools` are further tool packages, first on PATH.
(define (x86-package name archive sha256 urls kind dir script tools env)
  (declarations
   (source archive sha256 urls "source")
   (x86-step name archive kind dir script tools env)))
;; The same for a source another library already declares.
;; make and bash run under bash 2.05b as /bin/sh; everything else under
;; bash 5.2 (some configure scripts reject 2.05b as not POSIX).
(define x86-first-steps (list "make-4.4.1" "bash-5.2.15"))
(define (x86-step name archive kind dir script tools env)
  (declarations
   (unpack (string-append name "-source") ruix-system archive kind)
   (live-bootstrap-shell-step
    (if (member name x86-first-steps) "bash-2.05b" "bash-5.2.15")
    name "" "ruix.sh" (list) (list (generated-file "step/ruix.sh" script))
    (append tools x86-base-tools)
    (append (list (environment "SRC_DIR" dir)) x86-cc-env env)
    (list (list "src-tree" (string-append name "-source")))
    (list (copy-tree "src-tree" dir (string-append "src/" dir) "writable"))
    (list))))

;; Builds run as uid 0 inside the sandbox's user namespace; coreutils' and
;; tar's configure refuse that unless told it is intended.
(define run-as-root-env (environment "FORCE_UNSAFE_CONFIGURE" "1"))

;; Tools for the other step-1 packages.
(define x86-make (list "make-4.4.1" "bash-5.2.15"))

(define tools-x86_64
  (declarations
   native-x86_64
   (x86-package "make-4.4.1" "make-4.4.1.tar.gz"
                "dd16fb1d67bfab79a72f5e8390735c49e3e8e70b4945a15ab1f81ddb78658fb3"
                (gnu-mirror "make/make-4.4.1.tar.gz") "tar.gz" "make-4.4.1" gnu-x86_64-sh (list)
                (list (environment "CONFIGURE_FLAGS" "--without-guile")))
   (x86-package "bash-5.2.15" "bash-5.2.15.tar.gz"
                "13720965b5f4fc3a0d4b61dd37e7565c741da9a5be24edc2ae00182fc1b3588c"
                (gnu-mirror "bash/bash-5.2.15.tar.gz") "tar.gz" "bash-5.2.15" gnu-x86_64-sh (list "make-4.4.1")
                ;; As live-bootstrap's bash-5.2.15 step: musl has strtoimax (the
                ;; configure check misfires), PIPESIZE is fixed, and the /dev/fd and
                ;; /dev/stdin answers don't depend on the build sandbox.
                (list (environment "CONFIGURE_FLAGS" "--without-bash-malloc --enable-static-link bash_cv_dev_stdin=absent bash_cv_dev_fd=whacky")
                      (environment "PREPARE" ": > lib/sh/strtoimax.c; printf '%s\\n%s\\n' '#!/bin/sh' 'echo \"#define PIPESIZE 65536\"' > builtins/psize.sh")))
   (x86-package "sed-4.8" "sed-4.8.tar.xz"
                "f79b0cfea71b37a8eeec8490db6c5f7ae7719c35587f21edb0617f370eeff633"
                (gnu-mirror "sed/sed-4.8.tar.xz") "tar.xz" "sed-4.8" gnu-x86_64-sh x86-make (list))
   (x86-package "grep-3.12" "grep-3.12.tar.xz"
                "2649b27c0e90e632eadcd757be06c6e9a4f48d941de51e7c0f83ff76408a07b9"
                (gnu-mirror "grep/grep-3.12.tar.xz") "tar.xz" "grep-3.12" gnu-x86_64-sh x86-make
                (list (environment "CONFIGURE_FLAGS" "--disable-perl-regexp")))
   (x86-package "gawk-5.4.2" "gawk-5.4.2.tar.xz"
                "b95e4909533b5f988c6b5e5539b3b3ddf76e7d7df02ca2e5b5b7d6f62db78e6a"
                (gnu-mirror "gawk/gawk-5.4.2.tar.xz") "tar.xz" "gawk-5.4.2" gnu-x86_64-sh x86-make
                (list (environment "CONFIGURE_FLAGS" "--disable-extensions --disable-pma")))
   (x86-package "coreutils-9.4" "coreutils-9.4.tar.xz"
                "ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52"
                (gnu-mirror "coreutils/coreutils-9.4.tar.xz") "tar.xz" "coreutils-9.4" gnu-x86_64-sh x86-make
                (list (environment "CONFIGURE_FLAGS" "--enable-no-install-program=stdbuf --without-selinux --without-openssl --disable-libcap")
                      run-as-root-env))
   (x86-package "diffutils-3.10" "diffutils-3.10.tar.xz"
                "90e5e93cc724e4ebe12ede80df1634063c7a855692685919bfe60b556c9bd09e"
                (gnu-mirror "diffutils/diffutils-3.10.tar.xz") "tar.xz" "diffutils-3.10" gnu-x86_64-sh x86-make (list))
   (x86-package "findutils-4.10.0" "findutils-4.10.0.tar.xz"
                "1387e0b67ff247d2abde998f90dfbf70c1491391a59ddfecb8ae698789f0a4f5"
                (gnu-mirror "findutils/findutils-4.10.0.tar.xz") "tar.xz" "findutils-4.10.0" gnu-x86_64-sh x86-make (list))
   (x86-package "patch-2.8.1" "patch-2.8.1.tar.xz"
                "3240c7959c5347c8ed347e3c4201c0337bf4240d5cf09d68889e58eeaba30e17"
                (gnu-mirror "patch/patch-2.8.1.tar.xz") "tar.xz" "patch-2.8.1" gnu-x86_64-sh x86-make (list))
   (x86-package "tar-1.35" "tar-1.35.tar.xz"
                "4d62ff37342ec7aed748535323930c7cf94acf71c3591882b26a7ea50f3edc16"
                (gnu-mirror "tar/tar-1.35.tar.xz") "tar.xz" "tar-1.35" gnu-x86_64-sh x86-make (list run-as-root-env))
   (x86-package "gzip-1.15" "gzip-1.15.tar.xz"
                "9aa0cc780dec156b8282844833b342ab7cb08c25d2cd9a1869cdd0df31deff48"
                (gnu-mirror "gzip/gzip-1.15.tar.xz") "tar.xz" "gzip-1.15" gnu-x86_64-sh x86-make (list))
   ;; live-bootstrap pins the .tar.bz2 (176d510c...), which the unpack
   ;; builtin can't read; the .tar.gz is signed by the same key and unpacks
   ;; to an identical tree.
   (x86-package "xz-5.8.5" "xz-5.8.5.tar.gz"
                "7393bd41ebac79c9817547f27b599a55db5574978f5902453f5a9e6665fec789"
                (list "https://github.com/tukaani-project/xz/releases/download/v5.8.5/xz-5.8.5.tar.gz")
                "tar.gz" "xz-5.8.5" gnu-x86_64-sh x86-make
                (list (environment "CONFIGURE_FLAGS" "--disable-shared --disable-doc")))
   (x86-step "bzip2-1.0.8-x86_64" "bzip2-1.0.8.tar.gz" "tar.gz" "bzip2-1.0.8" bzip2-x86_64-sh x86-make (list))
   (x86-package "m4-1.4.19" "m4-1.4.19.tar.xz"
                "63aede5c6d33b6d9b13511cd0be2cac046f2e70fd0a07aa9573a04a82783af96"
                (gnu-mirror "m4/m4-1.4.19.tar.xz") "tar.xz" "m4-1.4.19" gnu-x86_64-sh x86-make (list))))

;; The build tools, newest first; the i686 ones remain behind them for
;; anything not yet replaced.
(define x86-new-tools
  (list "make-4.4.1" "bash-5.2.15" "coreutils-9.4" "sed-4.8" "grep-3.12" "gawk-5.4.2"
        "diffutils-3.10" "findutils-4.10.0" "patch-2.8.1" "tar-1.35" "gzip-1.15" "xz-5.8.5"
        "bzip2-1.0.8-x86_64" "m4-1.4.19"))
(define x86-tools (append x86-new-tools x86-compiler))

;; Step 1b: tools built with the step-1 tools: bison and flex (parsers),
;; bc and Perl (Linux's build needs all four). Their pregenerated parsers
;; and scanners are used as shipped (R3 exception).
(include-text perl-5.42.3-sh "bash/perl-5.42.3.sh")
(define tools-x86_64-2
  (declarations
   tools-x86_64
   (x86-package "bison-3.8.2" "bison-3.8.2.tar.xz"
                "9bba0214ccf7f1079c5d59210045227bcf619519840ebfa80cd3849cff5a5bf2"
                (gnu-mirror "bison/bison-3.8.2.tar.xz") "tar.xz" "bison-3.8.2" gnu-x86_64-sh x86-new-tools (list))
   (x86-package "flex-2.6.4" "flex-2.6.4.tar.gz"
                "e87aae032bf07c26f85ac0ed3250998c37621d95f8bd748b31f15b33c45ee995"
                (list "https://github.com/westes/flex/releases/download/v2.6.4/flex-2.6.4.tar.gz")
                "tar.gz" "flex-2.6.4" gnu-x86_64-sh (cons "bison-3.8.2" x86-new-tools)
                (list (environment "CONFIGURE_FLAGS" "--disable-shared")))
   (x86-package "bc-1.08.1" "bc-1.08.1.tar.xz"
                "515430115b3334c636317503460a0950dff79940aa3259ce2c1aa67c2881d023"
                (gnu-mirror "bc/bc-1.08.1.tar.xz") "tar.xz" "bc-1.08.1" gnu-x86_64-sh
                (append (list "flex-2.6.4" "bison-3.8.2") x86-new-tools)
                (list (environment "MAKE_FLAGS" "MAKEINFO=true")))
   (x86-package "perl-5.42.3" "perl-5.42.3.tar.xz"
                "c9387e1473a1866935cb047ece7c2e0a80767a3acdecb79d4a375f8a95970ddc"
                (list "https://www.cpan.org/src/5.0/perl-5.42.3.tar.xz") "tar.xz" "perl-5.42.3" perl-5.42.3-sh
                x86-new-tools (list (environment "STATIC_MUSL" (string-append "@input:" x86-static-musl))))))
(define x86-tools-2 (append (list "perl-5.42.3" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2") x86-tools))

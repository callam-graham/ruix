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
(define x86-static-musl "musl-1.2.5-x86_64-static")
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
   (x86-package "gawk-5.3.0" "gawk-5.3.0.tar.xz"
                "ca9c16d3d11d0ff8c69d79dc0b47267e1329a69b39b799895604ed447d3ca90b"
                (gnu-mirror "gawk/gawk-5.3.0.tar.xz") "tar.xz" "gawk-5.3.0" gnu-x86_64-sh x86-make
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
   (x86-package "patch-2.8" "patch-2.8.tar.xz"
                "f87cee69eec2b4fcbf60a396b030ad6aa3415f192aa5f7ee84cad5e11f7f5ae3"
                (gnu-mirror "patch/patch-2.8.tar.xz") "tar.xz" "patch-2.8" gnu-x86_64-sh x86-make (list))
   (x86-package "tar-1.34" "tar-1.34.tar.xz"
                "63bebd26879c5e1eea4352f0d03c991f966aeb3ddeb3c7445c902568d5411d28"
                (gnu-mirror "tar/tar-1.34.tar.xz") "tar.xz" "tar-1.34" gnu-x86_64-sh x86-make (list run-as-root-env))
   (x86-package "gzip-1.13" "gzip-1.13.tar.xz"
                "7454eb6935db17c6655576c2e1b0fabefd38b4d0936e0f87f48cd062ce91a057"
                (gnu-mirror "gzip/gzip-1.13.tar.xz") "tar.xz" "gzip-1.13" gnu-x86_64-sh x86-make (list))
   ;; live-bootstrap pins the .tar.bz2 (176d510c...), which the unpack
   ;; builtin can't read; the .tar.gz is signed by the same key and unpacks
   ;; to an identical tree.
   (x86-package "xz-5.6.4" "xz-5.6.4.tar.gz"
                "269e3f2e512cbd3314849982014dc199a7b2148cf5c91cedc6db629acdf5e09b"
                (list "https://github.com/tukaani-project/xz/releases/download/v5.6.4/xz-5.6.4.tar.gz")
                "tar.gz" "xz-5.6.4" gnu-x86_64-sh x86-make
                (list (environment "CONFIGURE_FLAGS" "--disable-shared --disable-doc")))
   (x86-step "bzip2-1.0.8-x86_64" "bzip2-1.0.8.tar.gz" "tar.gz" "bzip2-1.0.8" bzip2-x86_64-sh x86-make (list))
   (x86-package "m4-1.4.19" "m4-1.4.19.tar.xz"
                "63aede5c6d33b6d9b13511cd0be2cac046f2e70fd0a07aa9573a04a82783af96"
                (gnu-mirror "m4/m4-1.4.19.tar.xz") "tar.xz" "m4-1.4.19" gnu-x86_64-sh x86-make (list))))

;; The build tools, newest first; the i686 ones remain behind them for
;; anything not yet replaced.
(define x86-new-tools
  (list "make-4.4.1" "bash-5.2.15" "coreutils-9.4" "sed-4.8" "grep-3.12" "gawk-5.3.0"
        "diffutils-3.10" "findutils-4.10.0" "patch-2.8" "tar-1.34" "gzip-1.13" "xz-5.6.4"
        "bzip2-1.0.8-x86_64" "m4-1.4.19"))
(define x86-tools (append x86-new-tools x86-compiler))

;; Step 1b: tools built with the step-1 tools: bison and flex (parsers),
;; bc and Perl (Linux's build needs all four). Their pregenerated parsers
;; and scanners are used as shipped (R3 exception).
(include-text perl-5.42.0-sh "bash/perl-5.42.0.sh")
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
   (x86-package "perl-5.42.0" "perl-5.42.0.tar.xz"
                "73cf6cc1ea2b2b1c110a18c14bbbc73a362073003893ffcedc26d22ebdbdd0c3"
                (list "https://www.cpan.org/src/5.0/perl-5.42.0.tar.xz") "tar.xz" "perl-5.42.0" perl-5.42.0-sh
                x86-new-tools (list (environment "STATIC_MUSL" (string-append "@input:" x86-static-musl))))))
(define x86-tools-2 (append (list "perl-5.42.0" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2") x86-tools))

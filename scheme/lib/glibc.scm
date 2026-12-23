;; Phase 20: glibc and a GCC targeting it, for ruix's dynamically linked
;; packages (as Guix: glibc, dynamic linking, every library path fixed to
;; a store path). Built on R2.12's static toolchain and R3's Python:
;;   1. gcc-13.4.0-gnu-pass1: a C compiler for x86_64-unknown-linux-gnu,
;;      without a C library, to build glibc (Linux From Scratch's pass 1);
;;   2. glibc-2.44, with Linux 6.12.121's headers in its include/;
;;   3. gcc-13.4.0-gnu: C and C++, its sysroot glibc, executables' program
;;      interpreter glibc's loader by store path, RUNPATHs to glibc's and
;;      its own libraries, PIE and the stack protector by default;
;;   4. gcc-13.4.0-gnu-check: it builds a dynamically linked C++ program
;;      that runs.
;;   5. gcc-libs-13.4.0: that GCC's shared libraries alone, which packages
;;      load at run time (Phase 28), so none keeps the compiler.
;; glibc-2.44.tar.xz: the same from mirrors.kernel.org and
;; ftpmirror.gnu.org, and its GNU signature verifies (Andreas K. Huettel,
;; RSA key FD19E6D31B192EE4DC63EAD3DC2B16215ED5412A), checked 2026-12-11.
(import "system-x86_64.scm")
(import "python-cmake.scm")

(include-text gcc-13.4.0-gnu-pass1-sh "bash/gcc-13.4.0-gnu-pass1.sh")
(include-text glibc-2.44-sh "bash/glibc-2.44.sh")
(include-text gcc-13.4.0-gnu-sh "bash/gcc-13.4.0-gnu.sh")
(include-text gcc-libs-sh "bash/gcc-libs.sh")
(include-text shrink-runpath-c "c/shrink-runpath.c")

;; shrink-runpath (c/shrink-runpath.c): drops RUNPATH directories holding
;; none of a file's needed libraries, so a package refers only to the
;; store objects it loads from (the glibc GCC gives every program RUNPATHs
;; to glibc and to its own C++ libraries). Static, by R2.12's GCC.
(define shrink-runpath
  (package "shrink-runpath" ruix-system
    (phase-derivation
     "gcc" "bin/gcc"
     (list (package-input "gcc" "gcc-13.4.0" "out")
           (package-input "binutils" "binutils-2.43.1" "out")
           (package-input "musl" x86-static-musl "out"))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "compile"
       (list "@input:gcc/bin/gcc" "--sysroot=@input:musl" "-static" "-O2" "-Wall" "-Werror"
             "-o" "shrink-runpath" "shrink-runpath.c")
       (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin"))
       (list "gcc" "binutils" "musl") (list "out")
       (install-files "out" (list "shrink-runpath") (list "bin/shrink-runpath"))
       (configure-options) (working-directory "@build")
       (list (generated-file "shrink-runpath.c" shrink-runpath-c)))))))

(define glibc-version "2.44")
(define glibc-package "glibc-2.44")
(define gnu-gcc "gcc-13.4.0-gnu")
(define gcc-libs-package "gcc-libs-13.4.0")
(define gnu-gcc-lib64 (string-append "@input:" gnu-gcc "/x86_64-unknown-linux-gnu/lib64"))
(define gcc-archives (list "gcc-13.4.0.tar.xz" "gmp-6.3.0.tar.xz" "mpfr-4.1.1.tar.xz" "mpc-1.3.1.tar.gz"))
(define glibc-toolchain-env
  (list (environment "STATIC_MUSL" (string-append "@input:" x86-static-musl))
        (environment "NATIVE_BINUTILS" "@input:binutils-2.43.1")))

;; The C++ program R2's compiler checks print, built dynamically against
;; glibc and run, with glibc and the compiler's libraries visible (the
;; program finds them by its loader path and RUNPATH): its transcript is
;; the same as R2's static build of it.
(define gnu-gcc-check
  (package "gcc-13.4.0-gnu-check" ruix-system
    (phase-derivation
     "stage0" "bin/sha256sum"
     (list (package-input "stage0" "stage0-posix-x86" "out")
           (package-input "gcc" gnu-gcc "out")
           (package-input "binutils" "binutils-2.43.1" "out")
           (package-input "glibc" glibc-package "out"))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "compile" (list "@input:gcc/bin/g++" "-O2" "-o" "hello" "hello.cc")
       (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin"))
       (list "gcc" "binutils" "glibc") (list "out") (list) (configure-options)
       (working-directory "@build")
       (list (generated-file "hello.cc" cxx-check-program)
             (generated-file "expected.answers" (cxx-check-answers "13.4.0"))))
      (build-phase "run" (list "./hello") (list) (list "gcc" "glibc") (list "out")
                   (list) (configure-options) (working-directory "@build"))
      (build-phase
       "verify" (list "@input:stage0/bin/sha256sum" "-c" "expected.answers") (list)
       (list "stage0") (list "out")
       (install-files "out" (list "hello" "run.stdout") (list "bin/hello" "share/transcript"))
       (configure-options)
       (working-directory "@build"))))))

(define glibc-toolchain
  (declarations
   system-x86_64
   python-cmake
   (security-identity glibc-package "cpe:2.3:a:gnu:glibc:2.44")
   (source "glibc-2.44.tar.xz" "37f600f2bef3c5e8300147059568b2a2e40a7ad6ccc65ce942556d49429cc667"
           (gnu-mirror "glibc/glibc-2.44.tar.xz") "source")
   (system-step "gcc-13.4.0-gnu-pass1" gcc-13.4.0-gnu-pass1-sh gcc-archives "" "" (list)
                (list) glibc-toolchain-env (list))
   (system-step glibc-package glibc-2.44-sh (list "glibc-2.44.tar.xz") "" "" (list)
                (list "gcc-13.4.0-gnu-pass1" "python-3.13.18" "bison-3.8.2" "linux-headers-6.12.121")
                (cons (environment "LINUX_HEADERS" "@input:linux-headers-6.12.121") glibc-toolchain-env)
                (list))
   (system-step gnu-gcc gcc-13.4.0-gnu-sh gcc-archives "" "" (list)
                (list glibc-package)
                (cons (environment "GLIBC" (string-append "@input:" glibc-package)) glibc-toolchain-env)
                (list))
   gnu-gcc-check
   shrink-runpath
   (system-step gcc-libs-package gcc-libs-sh (list) "" "" (list)
                (list gnu-gcc glibc-package "shrink-runpath")
                (list (environment "GNU_GCC_LIBS" gnu-gcc-lib64))
                (list))))

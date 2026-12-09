;; Phase 7 R2, step 10: from the i686 bootstrap to x86_64-unknown-linux-musl.
;; GCC 4.7.4 (i686) builds cross binutils 2.43.1 and a GCC 10.5 cross
;; compiler: first C-only against the musl 1.2.6 headers, which builds musl
;; for x86_64, then C/C++ against that musl. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "gcc-deps.scm")

(include-text binutils-2.43.1-sh "bash/binutils-2.43.1.sh")
(include-text musl-1.2.6-x86_64-sh "bash/musl-1.2.6-x86_64.sh")
;; Upstream security fixes since musl 1.2.6, for every musl build of it.
(include-text musl-1.2.6-security-patch "bash/musl-1.2.6-security.patch")
(define musl-patch (generated-file "step/musl-1.2.6-security.patch" musl-1.2.6-security-patch))
(include-text gcc-10.5.0-cross-sh "bash/gcc-10.5.0-cross.sh")

(define x86_64-triplet "x86_64-unknown-linux-musl")
;; automake's dependency-style probe runs `env`, which this chain lacks;
;; GCC's sub-configures run later from make, so the answer is exported to
;; the whole step rather than set on the top-level configure only.
(define depstyle-env
  (list (environment "am_cv_CC_dependencies_compiler_type" "gcc3")
        (environment "am_cv_CXX_dependencies_compiler_type" "gcc3")))

;; GCC 4.7.4 (i686) first, then everything before it.
(define gcc-4.7.4-tools (append (list "gcc-4.7.4" "mpc-1.2.1" "mpfr-4.1.0" "gmp-6.2.1") gcc-boot-tools))
;; The i686 musl that GCC 4.7.4 links against, passed as compiler flags
;; (-idirafter for headers, -B for crt objects, -L for libraries):
;; C_INCLUDE_PATH and LIBRARY_PATH would leak into cross compilers too.
(define host-musl-env
  (list (environment "HOST_MUSL" "@input:musl-1.1.24-as")
        (environment "HOST_MUSL_LIBDIR" (musl-libdir "musl-1.1.24-as"))
        (environment "CC" (string-append "gcc -idirafter @input:musl-1.1.24-as/include -B"
                                         (musl-libdir "musl-1.1.24-as") "/"))
        (environment "CXX" (string-append "g++ -idirafter @input:musl-1.1.24-as/include -B"
                                          (musl-libdir "musl-1.1.24-as") "/"))
        (environment "LDFLAGS" (string-append "-static -L" (musl-libdir "musl-1.1.24-as")))))

;; A step whose source tree the orchestrator unpacks: `unpacked` is the
;; unpack package and `dir` its top directory, moved into place by the
;; script's src_unpack from @build/src.
(define (cross-step name step script archives unpacked dir tools env)
  (cross-step-with-files name step script archives (list) unpacked dir tools env))
;; The same, with further generated files (patches).
(define (cross-step-with-files name step script archives files unpacked dir tools env)
  (live-bootstrap-bash-step*
   name step "ruix.sh" archives
   (cons (generated-file "step/ruix.sh" script) files)
   tools env
   (if (equal? unpacked "") (list) (list (list "src-tree" unpacked)))
   (if (equal? unpacked "") (list) (list (copy-tree "src-tree" dir (string-append "src/" dir) "writable")))))

(define cross-x86_64
  (declarations
   gcc-4.7.4
   (source "binutils-2.43.1.tar.xz" "13f74202a3c4c51118b797a39ea4200d3f6cfbe224da6d1d95bb938480132dfd"
           (gnu-mirror "binutils/binutils-2.43.1.tar.xz") "source")
   (source "musl-1.2.6.tar.gz" "d585fd3b613c66151fc3249e8ed44f77020cb5e6c1e635a616d3f9f82460512a"
           (list "https://musl.libc.org/releases/musl-1.2.6.tar.gz") "source")
   (source "gcc-10.5.0.tar.xz" "25109543fdf46f397c347b5d8b7a2c7e5694a5a51cce4b9c6e1ea8a71ca307c1"
           (gnu-mirror "gcc/gcc-10.5.0/gcc-10.5.0.tar.xz") "source")
   (unpack "binutils-2.43.1-source" ruix-system "binutils-2.43.1.tar.xz" "tar.xz")
   (unpack "gcc-10.5.0-source" ruix-system "gcc-10.5.0.tar.xz" "tar.xz")
   ;; Cross binutils: runs on i686, targets x86_64.
   (cross-step "binutils-2.43.1-cross" "" binutils-2.43.1-sh (list)
               "binutils-2.43.1-source" "binutils-2.43.1" gcc-4.7.4-tools
               (cons (environment "HOST" musl-triplet) host-musl-env))
   (cross-step-with-files "musl-1.2.6-headers" "" musl-1.2.6-x86_64-sh (list "musl-1.2.6.tar.gz") (list musl-patch)
               "" "" gcc-4.7.4-tools
               (list (environment "MUSL_HEADERS_ONLY" "1")))
   (cross-step "gcc-10.5.0-cross-stage1" "gcc-10.5.0" gcc-10.5.0-cross-sh (list)
               "gcc-10.5.0-source" "gcc-10.5.0"
               (append (list "binutils-2.43.1-cross" "musl-1.2.6-headers") gcc-4.7.4-tools)
               (append depstyle-env (list (environment "GCC_STAGE" "1")
                     (environment "SYSROOT" "@input:musl-1.2.6-headers")
                     (environment "CROSS_BINUTILS" "@input:binutils-2.43.1-cross")
                     (environment "HOST_MUSL" "@input:musl-1.1.24-as")
                     (environment "HOST_MUSL_LIBDIR" (musl-libdir "musl-1.1.24-as"))
                     (environment "GMP" "@input:gmp-6.2.1")
                     (environment "MPFR" "@input:mpfr-4.1.0")
                     (environment "MPC" "@input:mpc-1.2.1"))))
   (cross-step-with-files "musl-1.2.6-x86_64" "" musl-1.2.6-x86_64-sh (list "musl-1.2.6.tar.gz") (list musl-patch)
               "" "" (append (list "gcc-10.5.0-cross-stage1" "binutils-2.43.1-cross" "musl-1.2.6-headers")
                             gcc-4.7.4-tools)
               (list (environment "MUSL_HEADERS_ONLY" "0")))
   (cross-step "gcc-10.5.0-cross" "gcc-10.5.0" gcc-10.5.0-cross-sh (list)
               "gcc-10.5.0-source" "gcc-10.5.0"
               (append (list "binutils-2.43.1-cross" "musl-1.2.6-x86_64") gcc-4.7.4-tools)
               (append depstyle-env (list (environment "GCC_STAGE" "2")
                     (environment "SYSROOT" "@input:musl-1.2.6-x86_64")
                     (environment "CROSS_BINUTILS" "@input:binutils-2.43.1-cross")
                     (environment "HOST_MUSL" "@input:musl-1.1.24-as")
                     (environment "HOST_MUSL_LIBDIR" (musl-libdir "musl-1.1.24-as"))
                     (environment "GMP" "@input:gmp-6.2.1")
                     (environment "MPFR" "@input:mpfr-4.1.0")
                     (environment "MPC" "@input:mpc-1.2.1"))))))

;; Phase 7 R2, step 11: native x86_64 binutils 2.43.1 and GCC 13.4.0, built
;; by the GCC 10.5 cross compiler as static x86_64 programs. This is the
;; toolchain that replaces the Buildroot SDK seed.
(include-text gcc-13.4.0-sh "bash/gcc-13.4.0.sh")
(include-text musl-1.2.6-x86_64-static-sh "bash/musl-1.2.6-x86_64-static.sh")
;; Binary tool variable name (AR) to its program name (ar).
(define (binutils-program tool)
  (cond ((equal? tool "AR") "ar") ((equal? tool "RANLIB") "ranlib") ((equal? tool "NM") "nm")
        ((equal? tool "STRIP") "strip") ((equal? tool "OBJDUMP") "objdump") (else "readelf")))
(define cross-tools (append (list "gcc-10.5.0-cross" "binutils-2.43.1-cross" "musl-1.2.6-x86_64")
                            gcc-4.7.4-tools))
(define native-x86_64
  (declarations
   cross-x86_64
   (source "gcc-13.4.0.tar.xz" "9c4ce6dbb040568fdc545588ac03c5cbc95a8dbf0c7aa490170843afb59ca8f5"
           (gnu-mirror "gcc/gcc-13.4.0/gcc-13.4.0.tar.xz") "source")
   (source "gmp-6.3.0.tar.xz" "a3c2b80201b89e68616f4ad30bc66aee4927c3ce50e33929ca819d5c43538898"
           (gnu-mirror "gmp/gmp-6.3.0.tar.xz") "source")
   (source "mpfr-4.1.1.tar.xz" "ffd195bd567dbaffc3b98b23fd00aad0537680c9896171e44fe3ff79e28ac33d"
           (gnu-mirror "mpfr/mpfr-4.1.1.tar.xz") "source")
   (source "mpc-1.3.1.tar.gz" "ab642492f5cf882b74aa0cb730cd410a81edcdbec895183ce930e706c1c759b8"
           (gnu-mirror "mpc/mpc-1.3.1.tar.gz") "source")
   (unpack "gcc-13.4.0-source" ruix-system "gcc-13.4.0.tar.xz" "tar.xz")
   (unpack "gmp-6.3.0-source" ruix-system "gmp-6.3.0.tar.xz" "tar.xz")
   (unpack "mpfr-4.1.1-source" ruix-system "mpfr-4.1.1.tar.xz" "tar.xz")
   (unpack "mpc-1.3.1-source" ruix-system "mpc-1.3.1.tar.gz" "tar.gz")
   (cross-step-with-files "musl-1.2.6-x86_64-static" "" musl-1.2.6-x86_64-static-sh (list "musl-1.2.6.tar.gz") (list musl-patch)
               "" "" cross-tools (list))
   (cross-step "binutils-2.43.1" "" binutils-2.43.1-sh (list)
               "binutils-2.43.1-source" "binutils-2.43.1" (cons "musl-1.2.6-x86_64-static" cross-tools)
               (list (environment "HOST" x86_64-triplet)
                     ;; Static programs: link against the static-only musl.
                     (environment "CC" "x86_64-unknown-linux-musl-gcc --sysroot=@input:musl-1.2.6-x86_64-static")
                     (environment "AR" "x86_64-unknown-linux-musl-ar")
                     (environment "RANLIB" "x86_64-unknown-linux-musl-ranlib")
                     (environment "NM" "x86_64-unknown-linux-musl-nm")
                     (environment "LDFLAGS" "-static")))
   (live-bootstrap-bash-step**
    "gcc-13.4.0" "" "ruix.sh" (list)
    (list (generated-file "step/ruix.sh" gcc-13.4.0-sh))
    (append (list "binutils-2.43.1" "musl-1.2.6-x86_64-static") cross-tools)
    ;; Configured as native, so name the x86_64 binary tools explicitly
    ;; rather than whatever `ar` comes first on PATH.
    (append
     depstyle-env
     (list (environment "MUSL" "@input:musl-1.2.6-x86_64")
           (environment "STATIC_MUSL" "@input:musl-1.2.6-x86_64-static")
           (environment "NATIVE_BINUTILS" "@input:binutils-2.43.1"))
     (apply append
            (map (lambda (tool)
                   (list (environment tool (string-append "@input:binutils-2.43.1/bin/" (binutils-program tool)))
                         (environment (string-append tool "_FOR_TARGET")
                                      (string-append "@input:binutils-2.43.1/bin/" (binutils-program tool)))))
                 (list "AR" "RANLIB" "NM" "STRIP" "OBJDUMP" "READELF"))))
    (list (list "gcc-src" "gcc-13.4.0-source") (list "gmp-src" "gmp-6.3.0-source")
          (list "mpfr-src" "mpfr-4.1.1-source") (list "mpc-src" "mpc-1.3.1-source"))
    (list (copy-tree "gcc-src" "gcc-13.4.0" "src/gcc-13.4.0" "writable")
          (copy-tree "gmp-src" "gmp-6.3.0" "src/gmp-6.3.0" "writable")
          (copy-tree "mpfr-src" "mpfr-4.1.1" "src/mpfr-4.1.1" "writable")
          (copy-tree "mpc-src" "mpc-1.3.1" "src/mpc-1.3.1" "writable"))
    ;; The new compiler's target-library configure scripts run test
    ;; programs, which link dynamically against musl by default.
    (list (runtime-mount "/lib/ld-musl-x86_64.so.1" "musl-1.2.6-x86_64" "lib/libc.so")))))

;; A compiler functional check: compile `source` (file `file`) with
;; `argv` (inputs named by label), run the program, and verify its
;; transcript against `answers` with stage0's sha256sum. `inputs` are
;; (label package) pairs; `env` is the compile phase's environment.
(define (compiler-check name inputs argv env file source answers)
  (package name ruix-system
    (phase-derivation
     "stage0" "bin/sha256sum"
     (cons (package-input "stage0" "stage0-posix-x86" "out")
           (map (lambda (input) (package-input (car input) (cadr input) "out")) inputs))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "compile" argv env (map car inputs) (list "out") (list) (configure-options)
       (working-directory "@build")
       (list (generated-file file source)
             (generated-file "expected.answers" answers)))
      (build-phase "run" (list "./hello") (list) (list) (list "out")
                   (list) (configure-options) (working-directory "@build"))
      (build-phase
       "verify" (list "@input:stage0/bin/sha256sum" "-c" "expected.answers") (list)
       (list "stage0") (list "out")
       (install-files "out" (list "hello" "run.stdout") (list "bin/hello" "share/transcript"))
       (configure-options)
       (working-directory "@build"))))))

;; The C++ check program used for GCC 4.7.4, printing the compiler version.
(define cxx-check-program gcc-4.7.4-check-program)
(define (cxx-check-answers version)
  (string-append (cxx-check-hash version) "  run.stdout\n"))
(define (cxx-check-hash version)
  (cond ((equal? version "10.5.0") "0f4d5feafbfd4e491ce22185da2b2a3a05f908ffe0ac855ff727fed0bd1fbc0c")
        ((equal? version "13.4.0") "a224cf3abf79d83345f56caa086203f9bc2f38ee08c64ce8d226664fc6dafd5e")
        (else (error "no expected transcript for this version"))))

;; The cross compiler builds a static x86_64 C++ program that runs here.
(define cross-x86_64-checks
  (declarations
   cross-x86_64
   (compiler-check
    "gcc-10.5.0-cross-check"
    (list (list "gcc" "gcc-10.5.0-cross") (list "binutils" "binutils-2.43.1-cross")
          (list "musl" "musl-1.2.6-x86_64"))
    (list "@input:gcc/bin/x86_64-unknown-linux-musl-g++" "-O2" "-static" "-o" "hello" "hello.cc")
    (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin"))
    "hello.cc" cxx-check-program (cxx-check-answers "10.5.0"))))

;; GCC 13.4.0 builds and runs a static x86_64 C++ program with its own
;; libstdc++, the native binutils and musl.
(define native-x86_64-checks
  (declarations
   native-x86_64
   (compiler-check
    "gcc-13.4.0-check"
    (list (list "gcc" "gcc-13.4.0") (list "binutils" "binutils-2.43.1")
          (list "musl" "musl-1.2.6-x86_64"))
    (list "@input:gcc/bin/g++" "-O2" "-static" "-o" "hello" "hello.cc")
    (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin"))
    "hello.cc" cxx-check-program (cxx-check-answers "13.4.0"))))

;; The GNU build system for new packages (Phases 18-20): one form for a
;; configure && make && make check && make install package. By default it
;; is built by the glibc GCC (glibc.scm) and linked dynamically against
;; glibc, as Guix's packages are: every library is found through RUNPATHs
;; to store paths. `(static-musl)` builds it with R2.12's GCC, statically
;; against musl, instead. The script is bash/gnu-build.sh (the recorded
;; bootstrap's gnu-x86_64.sh is unchanged). The test suite runs in the
;; build, as Guix's check phase does: a failing test fails the package.
;;
;;   (import "channel:ruix/scheme/lib/build-system.scm")
;;   (define hello
;;     (gnu-package "hello-2.12.2" "hello-2.12.2.tar.gz"
;;                  "5a9a996dc292cc24dcf411cee87e92f6aae5b8d13bd9c6819b4c7a9dce0818ab"
;;                  (gnu-mirror "hello/hello-2.12.2.tar.gz")))
;;
;; Options, after the URLs:
;;   (configure-flags "--without-x" ...)   further ./configure arguments
;;   (make-flags "MAKEINFO=true" ...)      further arguments to both make runs
;;   (prepare-commands "sed -i ... Makefile.in")  shell run before configure
;;   (build-inputs "zlib-1.4" ...)         more packages: on PATH, and their
;;                                         include/ and lib/ in CPPFLAGS/LDFLAGS
;;   (build-environment (environment "K" "V") ...)
;;   (source-directory "hello-2.12.2")     the archive's top directory
;;                                         (default: the package name)
;;   (test-target "test")                  the test suite's make target
;;                                         (default "check")
;;   (without-tests "reason")              do not run the test suite; the
;;                                         reason is required (tests that
;;                                         need the network, say)
;;   (runs-configure-as-root)              FORCE_UNSAFE_CONFIGURE=1 (coreutils, tar)
;;   (static-musl)                         link statically against musl (R2.12's
;;                                         GCC) instead of dynamically against glibc
;;
;; The archive must be .tar, .tar.gz or .tar.xz (the orchestrator's
;; unpacker). `ruix linkage` reports how an output is linked.

(import "tools-x86_64.scm")
(import "system-x86_64.scm")
(import "glibc.scm")

(include-text gnu-build-sh "bash/gnu-build.sh")

(define (configure-flags . flags) (%option "configure-flags" flags))
(define (make-flags . flags) (%option "make-flags" flags))
(define (prepare-commands text) (%option "prepare" (string-field "prepare commands" text)))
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

;; One package step, like x86-step but with the compiler settings in `env`
;; (x86-step's are R2.12's static musl ones).
(define (%gnu-step name archive kind dir tools env)
  (declarations
   (unpack (string-append name "-source") ruix-system archive kind)
   (live-bootstrap-shell-step
    "bash-5.2.15" name "" "ruix.sh" (list) (list (generated-file "step/ruix.sh" gnu-build-sh))
    (append tools x86-base-tools)
    (append (list (environment "SRC_DIR" dir)) env)
    (list (list "src-tree" (string-append name "-source")))
    (list (copy-tree "src-tree" dir (string-append "src/" dir) "writable"))
    (list))))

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

;; Search paths for the build inputs (static libraries and headers).
(define (%input-paths inputs subdir flag)
  (%flags (map (lambda (p) (string-append flag "@input:" p "/" subdir)) inputs)))

(define (gnu-package name archive sha256 urls . options)
  (let* ((opts (%options (string-append "gnu-package " name) options))
         (inputs (%get opts "build-inputs" (list)))
         (dir (%get opts "source-directory" name))
         (kind (%archive-kind archive))
         (static (equal? (%get opts "static-musl" 0) 1))
         (target (if (equal? (%get opts "without-tests" "") "")
                     (%get opts "test-target" "check")
                     ""))
         (env (append
               (list (environment "TEST_TARGET" target)
                     (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
                     (environment "CONFIGURE_FLAGS" (%flags (%get opts "configure-flags" (list))))
                     (environment "MAKE_FLAGS" (%flags (%get opts "make-flags" (list))))
                     (environment "PREPARE" (%get opts "prepare" ""))
                     (environment "CPPFLAGS" (%input-paths inputs "include" "-I"))
                     (environment "LDFLAGS"
                                  (if static
                                      (%input-paths inputs "lib" "-L")
                                      ;; Dynamic: libraries found at run time by store path.
                                      (string-append (%input-paths inputs "lib" "-L") " "
                                                     (%input-paths inputs "lib" "-Wl,-rpath,")))))
               (%compiler-env static)
               (if (equal? (%get opts "as-root" 0) 1) (list run-as-root-env) (list))
               (%get opts "build-environment" (list))))
         ;; x86-step adds the compiler and the base tools itself.
         (defaults (append (list "perl-5.42.3" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2") x86-new-tools))
         (compilers (if static (list) (list gnu-gcc glibc-package "shrink-runpath")))
         (tools (append compilers inputs
                        (filter (lambda (t) (not (member t inputs))) defaults))))
    (declarations
     glibc-toolchain
     (source archive sha256 urls "source")
     (%gnu-step name archive kind dir tools env))))

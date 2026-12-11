;; The GNU build system for new packages (Phases 18-19): one form for a
;; configure && make && make check && make install package, built by
;; R2.12's native GCC 13.4.0 and linked statically against musl. It is
;; x86-step with its own script (bash/gnu-build.sh; the recorded
;; bootstrap's gnu-x86_64.sh is unchanged), with named options instead of
;; positional arguments. The test suite runs in the build, as Guix's check
;; phase does: a failing test fails the package.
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
;;
;; The archive must be .tar, .tar.gz or .tar.xz (the orchestrator's
;; unpacker). Programs are static: an output needs nothing at run time but
;; its own files.

(import "tools-x86_64.scm")
(import "system-x86_64.scm")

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
                     (environment "LDFLAGS" (%input-paths inputs "lib" "-L")))
               (if (equal? (%get opts "as-root" 0) 1) (list run-as-root-env) (list))
               (%get opts "build-environment" (list))))
         ;; x86-step adds the compiler and the base tools itself.
         (defaults (append (list "perl-5.42.3" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2") x86-new-tools))
         (tools (append inputs (filter (lambda (t) (not (member t inputs))) defaults))))
    (declarations
     system-x86_64
     (source archive sha256 urls "source")
     (x86-step name archive kind dir gnu-build-sh tools env))))

;; Python packages (Phase 21): Python 3.13.18 built against glibc, and
;; python-package, which builds a package with its own PEP 517 backend and
;; runs its test suite against the installed package, as Guix's
;; python-build-system does (no pip, build or installer: ruix-pep517.py
;; calls the backend and unpacks the wheel itself).
;;
;;   (import "channel:ruix/scheme/lib/python-build-system.scm")
;;   (define python-idna
;;     (python-package "python-idna-3.22" "idna-3.22.tar.gz" "<sha256>"
;;                     (pypi-url "idna" "idna-3.22.tar.gz")
;;                     (python-build-inputs python-flit-core)
;;                     (python-test-inputs python-pytest)))
;;
;; Options, after the URLs (and those of build-system.scm: patches,
;; prepare-commands, post-install-commands, build-inputs for C libraries,
;; build-environment, source-directory, without-tests):
;;   (python-inputs "python-packaging-26.4" ...)   run-time dependencies,
;;       recorded in the installed package (lib/python3.13/site-packages/
;;       ruix-<name>.pth), so its scripts, and any program that adds the
;;       package's site-packages as a site directory, find them
;;   (python-build-inputs ...)   the build backend and other build-only
;;       packages (pyproject.toml's [build-system] requires)
;;   (python-test-inputs ...)    test-only packages (pytest)
;;   (test-command "python3 -m pytest -q tests")   default "python3 -m pytest"
;;
;; Package names are python-<name>-<version>, as Guix's are. A program
;; using installed packages from a profile sets RUIX_PYTHONPATH to their
;; site-packages directories (colon-separated): this Python adds each as a
;; site directory, so their dependencies follow.

(import "build-system.scm")
(import "libraries.scm")

(include-text python-build-sh "bash/python-build.sh")
(include-text ruix-pep517-py "python/ruix-pep517.py")

(define python-gnu "python-3.13.18-gnu")

;; Python's release archive, checked as R3's (python-cmake.scm). The
;; shared library, OpenSSL, SQLite, libffi (ctypes) and the compression
;; libraries are the glibc builds of libraries.scm.
(define python-3.13.18-gnu
  (gnu-package python-gnu "Python-3.13.18.tar.xz"
               "abb0102e6d4ae027509bcb82327d9dd85515b44a3ba8ad538cfc5e9847029f68"
               (list "https://www.python.org/ftp/python/3.13.18/Python-3.13.18.tar.xz")
               (source-directory "Python-3.13.18")
               (build-inputs "zlib-1.4-gnu" "xz-5.8.5-gnu" "bzip2-1.0.8-gnu" "libffi-3.8.3"
                             "sqlite-3.55.0" "openssl-3.5.10-gnu")
               (configure-flags "--enable-shared" "--without-ensurepip"
                                "--with-openssl=@input:openssl-3.5.10-gnu"
                                "--with-openssl-rpath=no")
               ;; make test is the CI subset (--fast-ci): resource-hungry
               ;; and network tests are skipped. These test cases are
               ;; ignored as well, for the build sandbox: builds run as uid 0
               ;; in a user namespace mapping no other ids, so the tests
               ;; that take that for real root (chown, setgroups,
               ;; initgroups, subprocess user= and group=, owner lookups,
               ;; tarfile restoring owners) fail; the tree's file times are
               ;; before 1980, which zip cannot store (ZipInfo.from_file);
               ;; there is no /etc/services (getservbyname); and ctypes.util's
               ;; find_library asks ld for libc in the standard system
               ;; directories, which ruix does not have.
               (test-target "test")
               (prepare-commands
                "printf '%s\n' test_chown test_fchown test_lchown test_chown_gid test_chown_with_root test_setgroups test_initgroups '*POSIXProcessTestCase.test_user' '*POSIXProcessTestCase.test_group' test_owner_no_follow_symlinks test_group_no_follow_symlinks '*MiscReadTest.test_extractall' '*MiscReadTest.test_extractall_pathlike_dir' '*MiscReadTest.test_extract_directory' '*MiscReadTest.test_extract_pathlike_dir' '*ZipInfoTests.test_from_file*' test_write_filtered_python_package testGetaddrinfo testGetServBy test_create_connection_service_name test_find_library_with_ld > ruix-test-ignores.txt")
               (build-environment
                (environment "EXTRATESTOPTS" "-j0 --ignorefile ruix-test-ignores.txt"))
               ;; RUIX_PYTHONPATH's directories are site directories, so the
               ;; ruix-*.pth files of installed packages add their dependencies.
               (post-install-commands
                "printf '%s\\n' \"import os, site; [site.addsitedir(p) for p in os.environ.get('RUIX_PYTHONPATH', '').split(':') if p]\" > \"${PREFIX}/lib/python3.13/site-packages/ruix-pythonpath.pth\" && \"${PREFIX}/bin/python3\" -c 'import ssl, sqlite3, ctypes, lzma, bz2, zlib; print(\"python ok\")'")))

(define (python-inputs . packages) (%option "python-inputs" packages))
(define (python-build-inputs . packages) (%option "python-build-inputs" packages))
(define (python-test-inputs . packages) (%option "python-test-inputs" packages))
(define (test-command text) (%option "test-command" (string-field "test command" text)))

;; A package's sdist on PyPI.
(define (pypi-url project file)
  (list (string-append "https://files.pythonhosted.org/packages/source/"
                       (substring project 0 1) "/" project "/" file)))

;; The list without repeats, first occurrences kept.
(define (%unique items)
  (let loop ((rest items) (acc (list)))
    (cond ((null? rest) (reverse acc))
          ((member (car rest) acc) (loop (cdr rest) acc))
          (else (loop (cdr rest) (cons (car rest) acc))))))

(define (%store-paths packages)
  (%flags (map (lambda (p) (string-append "@input:" p)) packages)))

(define (python-package name archive sha256 urls . options)
  (let* ((who (string-append "python-package " name))
         (opts (%check-options who (%options who options)
                               (append %common-options
                                       (list "python-inputs" "python-build-inputs"
                                             "python-test-inputs" "test-command"))))
         (inputs (%get opts "python-inputs" (list)))
         (build-only (%get opts "python-build-inputs" (list)))
         (test-only (%get opts "python-test-inputs" (list)))
         (c-inputs (%get opts "build-inputs" (list)))
         (tools (%unique (append (list python-gnu gnu-gcc glibc-package "shrink-runpath")
                                 inputs build-only test-only c-inputs x86-new-tools))))
    (declarations
     libraries
     python-3.13.18-gnu
     glibc-toolchain
     (%build-step name archive sha256 urls (%get opts "source-directory" name)
                  (string-append build-common-sh python-build-sh) tools
                  (append
                   (list (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
                         (environment "PREPARE" (%get opts "prepare" ""))
                         (environment "POST_INSTALL" (%get opts "post-install" ""))
                         (environment "PYTHON_INPUTS" (%store-paths inputs))
                         (environment "PYTHON_BUILD_INPUTS" (%store-paths build-only))
                         (environment "PYTHON_TEST_INPUTS" (%store-paths test-only))
                         (environment "TEST_COMMAND" (%get opts "test-command" "python3 -m pytest"))
                         (environment "CPPFLAGS" (%input-paths c-inputs "include" "-I"))
                         (environment "LDFLAGS" (string-append (%input-paths c-inputs "lib" "-L") " "
                                                               (%input-paths c-inputs "lib" "-Wl,-rpath,")))
                         (environment "RUNPATH" (%runpath c-inputs)))
                   (%compiler-env #f)
                   (%get opts "build-environment" (list)))
                  (list)
                  (cons (generated-file "step/ruix-pep517.py" ruix-pep517-py)
                        (%patch-files (%get opts "patches" (list))))
                  (list)))))

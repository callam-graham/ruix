;; Go (Phase 21): the Go toolchain bootstrapped from source, and
;; go-package, which builds a Go module offline against pinned modules and
;; runs its tests in the build.
;;
;; The toolchain follows Go's own bootstrap: Go 1.4 (the last release
;; written in C, compiled by R2.12's GCC) builds 1.17.13, which builds
;; 1.20.14, then 1.22.12, 1.24.13 and 1.27.5, each needing the one before.
;; Archive hashes are those go.dev publishes (go1.4-bootstrap-20171003's
;; is the one Go's documentation and other distributions record). Programs
;; are built with cgo off, so they are static and need no C library.
;;
;;   (import "channel:ruix/scheme/lib/go-build-system.scm")
;;   (import "age-go-modules.scm")     ; from `ruix import go-modules go.sum`
;;   (define age
;;     (go-package "age-1.4.0" "age-1.4.0.tar.gz" "<sha256>" (list "<url>")
;;                 age-go-modules
;;                 (go-packages "./cmd/...")))
;;
;; Options, after the module list (and patches, prepare-commands,
;; post-install-commands, build-environment, source-directory and
;; without-tests from build-system.scm):
;;   (go-packages "./cmd/age" ...)        what to build and install ("./...")
;;   (go-test-packages "./..." ...)       what to test ("./...")
;;   (go-ldflags "-X main.Version=1.4.0") further linker flags

(import "build-system.scm")

(include-text go-toolchain-sh "bash/go-toolchain.sh")
(include-text go-build-sh "bash/go-build.sh")

(define go-package-name "go-1.27.5")

;; The standard library tests run for the final Go: those that do not
;; assume a full host. os, os/..., net/..., syscall, context (its examples
;; dial the network) and the testenv helpers expect /etc/passwd entries, a
;; host name, /usr/bin and network listeners, which the build sandbox does
;; not have.
(define %go-tested-packages
  (string-join
   (list "archive/..." "bufio" "bytes" "cmp" "compress/..." "container/..." "crypto/..."
         "encoding/..." "errors" "flag" "fmt" "go/ast" "go/parser" "go/printer" "go/scanner"
         "go/token" "hash/..." "html/..." "image/..." "index/..." "iter" "maps" "math/..."
         "mime" "path/..." "reflect" "regexp/..." "slices" "sort" "strconv" "strings"
         "sync/..." "text/..." "time" "unicode/..." "unique")
   " "))

;; (name archive sha256 previous tests)
(define %go-ladder
  (list (list "go-1.4" "go1.4-bootstrap-20171003.tar.gz"
              "f4ff5b5eb3a3cae1c993723f3eab519c5bae18866b5e5f96fe1102f0cb5c3e52" "" "")
        (list "go-1.17.13" "go1.17.13.src.tar.gz"
              "a1a48b23afb206f95e7bbaa9b898d965f90826f6f1d1fc0c1d784ada0cd300fd" "go-1.4" "")
        (list "go-1.20.14" "go1.20.14.src.tar.gz"
              "1aef321a0e3e38b7e91d2d7eb64040666cabdcc77d383de3c9522d0d69b67f4e" "go-1.17.13" "")
        (list "go-1.22.12" "go1.22.12.src.tar.gz"
              "012a7e1f37f362c0918c1dfa3334458ac2da1628c4b9cf4d9ca02db986e17d71" "go-1.20.14" "")
        (list "go-1.24.13" "go1.24.13.src.tar.gz"
              "639a6204c2486b137df1eb6e78ee3ed038f9877d0e4b5a465e796a2153f858d7" "go-1.22.12" "")
        (list "go-1.27.5" "go1.27.5.src.tar.gz"
              "72b8bac669666b1a72706f0703babf8936f316183afd4cdc479adb2a59b34779" "go-1.24.13"
              %go-tested-packages)))

(define (%go-rung entry)
  (let ((name (car entry)) (archive (cadr entry)) (sha256 (caddr entry))
        (previous (list-ref entry 3)) (tests (list-ref entry 4)))
    (%build-step name archive sha256
                 (list (string-append "https://dl.google.com/go/" archive)
                       (string-append "https://go.dev/dl/" archive))
                 "go" go-toolchain-sh
                 (append (if (equal? previous "") (list) (list previous)) x86-new-tools)
                 (append (list (environment "GO_BOOTSTRAP"
                                            (if (equal? previous "") ""
                                                (string-append "@input:" previous "/lib/go")))
                               (environment "GO_TESTS" tests)
                               (environment "TESTS_NOT_RUN_BECAUSE" ""))
                         x86-cc-env)
                 (list) (list) (list))))

(define go-toolchain
  (apply declarations
         (append (list glibc-toolchain)
                 (map %go-rung %go-ladder)
                 (list (security-identity go-package-name "cpe:2.3:a:golang:go:1.27.5")))))

(define (go-packages . packages) (%option "go-packages" packages))
(define (go-test-packages . packages) (%option "go-test-packages" packages))
(define (go-ldflags . flags) (%option "go-ldflags" flags))

;; A module file's seed name: its SHA-256 keeps it unique and within the
;; store's name rules (module paths can be long and contain capitals).
(define (%go-file module)
  (string-append "go-" (substring (list-ref module 4) 0 24) "." (list-ref module 3)))
(define (%go-source module)
  (source (%go-file module) (list-ref module 4)
          (list (string-append "https://proxy.golang.org/" (cadr module) "/@v/"
                               (caddr module) "." (list-ref module 3)))
          "source"))
(define (%go-line module)
  (string-append (%go-file module) " " (cadr module) " " (caddr module) " " (list-ref module 3)))

;; `modules` is the list `ruix import go-modules` writes from go.sum.
(define (go-package name archive sha256 urls modules . options)
  (let* ((who (string-append "go-package " name))
         (opts (%check-options who (%options who options)
                               (list "patches" "prepare" "post-install" "build-environment"
                                     "source-directory" "without-tests" "go-packages"
                                     "go-test-packages" "go-ldflags"))))
    (declarations
     go-toolchain
     (apply declarations (map %go-source modules))
     (%build-step name archive sha256 urls (%get opts "source-directory" name)
                  (string-append build-common-sh go-build-sh)
                  (append (list go-package-name) x86-new-tools)
                  (append
                   (list (environment "GO" (string-append "@input:" go-package-name))
                         (environment "GO_MODULES" (string-join (map %go-line modules) "\n"))
                         (environment "GO_PACKAGES" (%flags (%get opts "go-packages" (list "./..."))))
                         (environment "GO_TEST_PACKAGES"
                                      (%flags (%get opts "go-test-packages" (list "./..."))))
                         (environment "GO_LDFLAGS" (%flags (%get opts "go-ldflags" (list))))
                         (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
                         (environment "PREPARE" (%get opts "prepare" ""))
                         (environment "POST_INSTALL" (%get opts "post-install" ""))
                         (environment "TRIPLET" "x86_64-unknown-linux-musl"))
                   (%get opts "build-environment" (list)))
                  (map %go-file modules)
                  (%patch-files (%get opts "patches" (list)))
                  (list)))))

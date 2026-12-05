;; Phase 7 R5: uutils coreutils 0.12.0 (the multicall `coreutils` with only
;; `echo`, as in the Phase 3-6 full core profile), built by the
;; source-built cargo 1.98.1; its crate archive is pinned by crates.io's
;; checksum and every dependency from its own Cargo.lock (uutils-crates.scm),
;; and full-core-profile: core-profile plus bin/coreutils and bin/echo.
(import "system-x86_64.scm")
(import "rust-bootstrap.scm")
(import "ruix-self.scm")
(import "uutils-crates.scm")

(include-text uutils-0.12.0-only-sh "bash/uutils-0.12.0.sh")
(define uutils-0.12.0-sh (string-append cargo-musl-sh uutils-0.12.0-only-sh))

(define full-core-profile-links
  (append core-profile-links
          (list (list "bin/coreutils" "uutils" "bin/coreutils")
                (list "bin/echo" "uutils" "bin/coreutils"))))

(define uutils
  (declarations
   (source "uutils-coreutils-0.12.0.tar.gz" "a179dc3f3af0389cbd0a8d238ea047abbd72b47225bb49cbadb9a3824a44938e"
           (list "https://static.crates.io/crates/coreutils/coreutils-0.12.0.crate")
           "source")
   (apply declarations (map crate-source uutils-crates))
   (system-step "uutils-0.12.0" uutils-0.12.0-sh
                (cons "uutils-coreutils-0.12.0.tar.gz" (map crate-file uutils-crates)) "" "" (list)
                (list system-musl "rustc-1.98.1" "gcc-13.4.0-shared")
                (list (environment "RUST" "@input:rustc-1.98.1")
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-profile "full-core-profile" full-core-profile-links
                   (list (list "uutils" "uutils-0.12.0")))))

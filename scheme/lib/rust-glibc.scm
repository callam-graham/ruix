;; Rust programs linked dynamically against glibc (Phase 27): the
;; standard library for x86_64-unknown-linux-gnu, built by the
;; source-built rustc 1.98.1 from its own source archive
;; (bash/rust-std-gnu.sh). cargo-package's `(link-against-glibc)` uses it,
;; for programs that load glibc libraries (niri loads Mesa's), which a
;; static musl program cannot.
(import "rust-bootstrap.scm")

(include-text rust-std-gnu-sh "bash/rust-std-gnu.sh")

(define rust-std-gnu "rust-std-1.98.1-gnu")

(define rust-glibc
  (declarations
   rust-bootstrap
   (system-step rust-std-gnu rust-std-gnu-sh (list "rustc-1.98.1-src.tar.xz") "" "" (list)
                (list system-musl "rustc-1.98.1" "gcc-13.4.0-shared")
                (list (environment "RUST" "@input:rustc-1.98.1")
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)))

;; Rust programs linked dynamically against glibc (Phase 27): rustc and
;; cargo 1.98.1 running on glibc (bash/rustc-gnu.sh), built by x.py from
;; R4's rustc 1.97.1 against llvm-23.1.8's shared libLLVM (llvm.scm).
;; cargo-package's `(link-against-glibc)` builds with it, for programs that
;; load glibc libraries (niri loads Mesa's), which a static musl program
;; cannot; their build scripts and procedural macros are glibc programs
;; too, so bindgen can load libclang. Recipes using `(link-against-glibc)`
;; import this file. Chain entry: scheme/chains/desktop-rust.scm (CI stage
;; `desktop-rust`).
(import "rust-bootstrap.scm")
(import "libraries.scm")
(import "llvm.scm")

(include-text rustc-gnu-only-sh "bash/rustc-gnu.sh")
(define rustc-gnu-sh (string-append rustc-xpy-sh rustc-gnu-only-sh))

(define rust-glibc
  (declarations
   rust-bootstrap
   glibc-toolchain
   openssl-gnu
   llvm
   (system-step rustc-gnu-package-name rustc-gnu-sh (list "rustc-1.98.1-src.tar.xz") "" "" (list)
                (list system-musl "rustc-1.97.1" "llvm-rust-1.98.1" "gcc-13.4.0-shared"
                      "python-3.13.18" "openssl-3.5.10" llvm-package gnu-gcc glibc-package
                      "openssl-3.5.10-gnu")
                (list (environment "VERSION" "1.98.1")
                      (environment "PREV" "@input:rustc-1.97.1")
                      (environment "LLVM" "@input:llvm-rust-1.98.1")
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "OPENSSL" "@input:openssl-3.5.10")
                      (environment "LLVM_GNU" (string-append "@input:" llvm-package))
                      (environment "GNU_GCC" (string-append "@input:" gnu-gcc))
                      (environment "GLIBC" (string-append "@input:" glibc-package))
                      (environment "OPENSSL_GNU" "@input:openssl-3.5.10-gnu"))
                system-musl-mounts)))

;; rustc and cargo running on glibc, for Rust programs linked against
;; glibc (Phase 27 step 5; cargo-package's `(link-against-glibc)`), a CI
;; stage of its own between scheme/chains/desktop-llvm.scm and
;; scheme/chains/desktop.scm.
;;   ruix build scheme/chains/desktop-rust.scm --store DIR
(import "../lib/rust-glibc.scm")
(module rust-glibc
        (root "rustc-1.98.1-gnu" "out"))

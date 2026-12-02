;; Phase 7 R4 entry point, as far as the Rust chain goes today: mrustc
;; 0.12.0, the LLVM 20 that rustc 1.90.0 ships, and rustc 1.90.0 with
;; cargo compiled by mrustc, built from the stage0 seed.
;;   ruix build scheme/chains/r4.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "mrustc-0.12.0" "out")
        (root "llvm-rust-1.90.0" "out")
        (root "rustc-1.90.0-mrustc" "out"))

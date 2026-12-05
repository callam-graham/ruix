;; Phase 7 R4 entry point: the LLVM 22 of rustc 1.98.1's source, for the x.py builds of
;; 1.96.1 to 1.98.1, from the stage0 seed.
;;   ruix build scheme/chains/r4-llvm22.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "llvm-rust-1.98.1" "out"))

;; Phase 7 R4 entry point: rustc 1.96.1, 1.97.1 and 1.98.1, each built with x.py by the
;; previous one (LLVM 22), the end of the Rust ladder, from the stage0 seed.
;;   ruix build scheme/chains/r4-1.98.1.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "rustc-1.98.1" "out"))

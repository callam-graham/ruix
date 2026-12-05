;; Phase 7 R4 entry point: rustc 1.92.0, 1.93.1, 1.94.1 and 1.95.0, each built with x.py by
;; the previous one (LLVM 20), after r4-1.91.1.scm, from the stage0 seed.
;;   ruix build scheme/chains/r4-1.95.0.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "rustc-1.95.0" "out"))

;; Phase 7 R4 entry point: rustc 1.91.1 and cargo, built with x.py by the
;; rustc 1.90.0 of run_rustc (r4-run.scm), from the stage0 seed.
;;   ruix build scheme/chains/r4-1.91.1.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "rustc-1.91.1" "out"))

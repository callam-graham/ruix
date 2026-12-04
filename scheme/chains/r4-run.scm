;; Phase 7 R4 entry point: mrustc's run_rustc, the standard library and an
;; optimised, dynamically linked rustc 1.90.0 built by the mrustc-built
;; rustc (with r4.scm's steps beneath it), built from the stage0 seed.
;;   ruix build scheme/chains/r4-run.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "rustc-1.90.0-run" "out"))

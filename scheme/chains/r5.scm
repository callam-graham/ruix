;; Phase 7 R5 entry point: the `ruix` command and `ruix-init`, built from a
;; pinned ruix commit by the source-built rustc 1.98.1, and Bubblewrap, from
;; the stage0 seed.
;;   ruix build scheme/chains/r5.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(import "../lib/ruix-self.scm")
(module (declarations rust-bootstrap ruix-self)
        (root "ruix" "out")
        (root "bubblewrap-0.13.1" "out"))

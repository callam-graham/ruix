;; Phase 7 R5 entry point: the `ruix` command and `ruix-init`, built from a
;; pinned ruix commit by the source-built rustc 1.98.1, Bubblewrap, and the
;; full core profile (core-profile plus uutils), from the stage0 seed.
;;   ruix build scheme/chains/r5.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(import "../lib/ruix-self.scm")
(import "../lib/uutils.scm")
(module (declarations rust-bootstrap ruix-self uutils)
        (root "ruix" "out")
        (root "bubblewrap-0.13.1" "out")
        (root "full-core-profile" "out"))

;; Phase 7 R2.3 entry point: TinyCC 0.9.26 bootstrapped by MesCC, then
;; TinyCC 0.9.27 (i386), with the live-bootstrap library check.
;;   ruix build scheme/chains/tcc.scm --store DIR
(import "../lib/tcc.scm")
(module tcc-checks
        (root "tcc-0.9.26" "out")
        (root "tcc-0.9.27" "out")
        (root "tcc-0.9.26-check" "out"))

;; Phase 7 R2.6 entry point: grep, gawk, diffutils and m4 built by the
;; musl-linked tcc, from the stage0 seed.
;;   ruix build scheme/chains/musl-tools.scm --store DIR
(import "../lib/musl-tools.scm")
(module musl-tools (root "m4-1.4.7" "out"))

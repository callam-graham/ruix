;; Phase 7 R2.2 entry point: GNU Mes 0.28 and the Mes C library, built from
;; the stage0-posix hex0 seed, for i386 (the R2 chain) and x86_64, each
;; checked against live-bootstrap's checksums for the same step.
;;   ruix build scheme/chains/mes.scm --store DIR
(import "../lib/mes.scm")
(module mes-checks
        (root "mes-x86" "out")
        (root "mes" "out")
        (root "mes-x86-check" "out")
        (root "mes-check" "out"))

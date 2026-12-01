;; Phase 7 R2.4 entry point: make, patch, gzip, tar, sed, bzip2, coreutils,
;; yacc and bash, built by kaem and tcc-0.9.27 from the stage0 seed, with
;; checks against live-bootstrap's checksums.
;;   ruix build scheme/chains/kaem-tools.scm --store DIR
(import "../lib/kaem-tools.scm")
(module kaem-tools-checks
        (root "bash-2.05b" "out")
        (root "make-3.82" "out")
        (root "bzip2-1.0.8" "out")
        (root "patch-2.5.9-check" "out") (root "gzip-1.2.4-check" "out") (root "tar-1.12-check" "out") (root "sed-4.0.9-check" "out") (root "coreutils-5.0-check" "out") (root "oyacc-6.6-check" "out") (root "bash-2.05b-check" "out"))

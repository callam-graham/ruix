;; Phase 7 R2.8 entry point: GCC 4.0.4 (C, i686-musl) compiled by tcc,
;; from the stage0 seed.
;;   ruix build scheme/chains/gcc-boot.scm --store DIR
(import "../lib/gcc-boot.scm")
(module gcc-boot-checks (root "gcc-4.0.4-boot" "out") (root "gcc-4.0.4-boot-check" "out"))

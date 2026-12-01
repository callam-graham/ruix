;; Phase 7 R2.5 entry point: musl 1.1.24 and a musl-linked tcc (i386),
;; from the stage0 seed.
;;   ruix build scheme/chains/musl-boot.scm --store DIR
(import "../lib/musl-boot.scm")
(module musl-boot (root "tcc-0.9.27-musl" "out") (root "musl-1.1.24" "out"))

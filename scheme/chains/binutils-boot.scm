;; Phase 7 R2.7 entry point: binutils 2.30 (i686) from the stage0 seed.
;;   ruix build scheme/chains/binutils-boot.scm --store DIR
(import "../lib/binutils-boot.scm")
(module binutils-boot (root "binutils-2.30" "out"))

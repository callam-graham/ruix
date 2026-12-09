;; Phase 7 R2.12 entry point: Linux 6.12.121 (x86_64_defconfig) built on
;; the R2 toolchain, from the stage0 seed.
;;   ruix build scheme/chains/linux-x86_64.scm --store DIR
(import "../lib/linux-x86_64.scm")
(module (declarations linux-x86_64)
        (root "linux-config-6.12.121" "out")
        (root "linux-6.12.121" "out"))

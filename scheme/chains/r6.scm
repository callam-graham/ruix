;; Phase 7 R6 entry point: the image tools (e2fsprogs, mtools, NASM,
;; Syslinux) built on the R2 toolchain, and the image-tools-profile that
;; `ruix image --tools` takes, from the stage0 seed.
;;   ruix build scheme/chains/r6.scm --store DIR
(import "../lib/system-x86_64.scm")
(import "../lib/image-tools.scm")
(module (declarations system-x86_64 image-tools)
        (root "e2fsprogs-1.47.4" "out")
        (root "mtools-4.0.50" "out")
        (root "nasm-3.01" "out")
        (root "syslinux-6.03" "out")
        (root "image-tools-profile" "out"))

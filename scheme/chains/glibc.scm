;; Phase 20: glibc 2.44, the GCC 13.4.0 that targets it, and shrink-runpath,
;; on R2.12 and R3.
;;   ruix build scheme/chains/glibc.scm --store DIR
(import "../lib/glibc.scm")
(module glibc-toolchain
        (root "glibc-2.44" "out")
        (root "gcc-13.4.0-gnu" "out")
        (root "gcc-13.4.0-gnu-check" "out")
        (root "shrink-runpath" "out"))

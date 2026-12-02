;; Phase 7 R2.12 entry point: current GNU build tools for x86_64 (make,
;; bash, coreutils, sed, grep, gawk, diffutils, findutils, patch, tar,
;; gzip, xz, bzip2, m4), built by the native GCC 13.4.0, from the stage0
;; seed.
;;   ruix build scheme/chains/tools-x86_64.scm --store DIR
(import "../lib/tools-x86_64.scm")
(module (declarations tools-x86_64)
        (root "make-4.4.1" "out")
        (root "bash-5.2.15" "out")
        (root "coreutils-9.4" "out")
        (root "sed-4.8" "out")
        (root "grep-3.12" "out")
        (root "gawk-5.3.0" "out")
        (root "diffutils-3.10" "out")
        (root "findutils-4.10.0" "out")
        (root "patch-2.8" "out")
        (root "tar-1.34" "out")
        (root "gzip-1.13" "out")
        (root "xz-5.6.4" "out")
        (root "bzip2-1.0.8-x86_64" "out")
        (root "m4-1.4.19" "out"))

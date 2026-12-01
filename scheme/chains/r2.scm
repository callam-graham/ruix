;; Phase 7 R2 entry point, as far as the chain goes today: everything from
;; the stage0-posix hex0 seed, through the i386 chain to GCC 4.7.4, to the
;; native x86_64-unknown-linux-musl binutils 2.43.1 and GCC 13.4.0, with
;; every check derivation (live-bootstrap checksum comparisons and
;; functional tests).
;;   ruix build scheme/chains/r2.scm --store DIR
(import "../lib/stage0-checks.scm")
(import "../lib/cross-x86_64.scm")
(module stage0-check mes-checks tcc-checks kaem-tools-checks gcc-boot-checks gcc-4.7.4-checks
        cross-x86_64-checks native-x86_64-checks
        (root "stage0-posix-check" "out")
        (root "mes-check" "out")
        (root "mes-x86-check" "out")
        (root "tcc-0.9.26-check" "out")
        (root "patch-2.5.9-check" "out")
        (root "gzip-1.2.4-check" "out")
        (root "tar-1.12-check" "out")
        (root "sed-4.0.9-check" "out")
        (root "coreutils-5.0-check" "out")
        (root "oyacc-6.6-check" "out")
        (root "bash-2.05b-check" "out")
        (root "make-3.82" "out")
        (root "bzip2-1.0.8" "out")
        (root "gcc-4.0.4-boot" "out")
        (root "gcc-4.0.4-boot-check" "out")
        (root "gcc-4.7.4" "out")
        (root "gcc-4.7.4-check" "out")
        (root "gcc-10.5.0-cross" "out")
        (root "gcc-10.5.0-cross-check" "out")
        (root "binutils-2.43.1" "out")
        (root "gcc-13.4.0" "out")
        (root "gcc-13.4.0-check" "out"))

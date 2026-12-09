;; Phase 7 R3 entry point: Python 3.13.18 and CMake 3.31.10 (and, through
;; R2.12, Perl 5.42.3) built from source on the R2 toolchain, from the
;; stage0 seed.
;;   ruix build scheme/chains/r3.scm --store DIR
(import "../lib/python-cmake.scm")
(module (declarations python-cmake)
        (root "python-3.13.18" "out")
        (root "cmake-3.31.10" "out")
        (root "perl-5.42.3" "out"))

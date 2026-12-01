;; Phase 7 R2.9 entry point: GCC 4.7.4 (C, C++; i686-musl) built by
;; GCC 4.0.4, from the stage0 seed, with its C++ functional check.
;;   ruix build scheme/chains/gcc-4.7.4.scm --store DIR
(import "../lib/gcc-deps.scm")
(module gcc-4.7.4-checks (root "gcc-4.7.4" "out") (root "gcc-4.7.4-check" "out"))

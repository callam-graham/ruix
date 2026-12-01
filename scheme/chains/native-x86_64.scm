;; Phase 7 R2.11 entry point: native x86_64-unknown-linux-musl binutils
;; 2.43.1 and GCC 13.4.0, from the stage0 seed, with the cross and native
;; C++ functional checks.
;;   ruix build scheme/chains/native-x86_64.scm --store DIR
(import "../lib/cross-x86_64.scm")
(module (declarations cross-x86_64-checks native-x86_64-checks)
        (root "gcc-13.4.0" "out")
        (root "binutils-2.43.1" "out")
        (root "gcc-10.5.0-cross-check" "out")
        (root "gcc-13.4.0-check" "out"))

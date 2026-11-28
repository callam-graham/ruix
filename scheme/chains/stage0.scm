;; Entry point for the Phase 7 source bootstrap chain:
;;   ruix build scheme/chains/stage0.scm --store DIR
;; fetches the pinned stage0-posix release, builds it from its hex0 seed, and
;; runs the toolchain's functional check derivation.
(import "../lib/stage0-checks.scm")
(module stage0-check
        (root "stage0-posix" "out")
        (root "stage0-posix-check" "out"))

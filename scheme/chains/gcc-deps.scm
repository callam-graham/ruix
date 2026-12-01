;; Phase 7 R2.9a entry point: GMP, MPFR and MPC built by GCC 4.0.4.
;;   ruix build scheme/chains/gcc-deps.scm --store DIR
(import "../lib/gcc-deps.scm")
(module gcc-deps (root "mpc-1.2.1" "out"))

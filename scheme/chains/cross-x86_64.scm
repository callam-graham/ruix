;; Phase 7 R2.10 entry point: an i686 → x86_64-unknown-linux-musl GCC 10.5
;; cross toolchain with musl 1.2.6, from the stage0 seed, with its C++
;; functional check (a static x86_64 program, run on this host).
;;   ruix build scheme/chains/cross-x86_64.scm --store DIR
(import "../lib/cross-x86_64.scm")
(module cross-x86_64-checks (root "gcc-10.5.0-cross" "out") (root "gcc-10.5.0-cross-check" "out"))

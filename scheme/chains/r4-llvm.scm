;; Phase 7 R4, first stage: mrustc 0.12.0 and the LLVM 20 that rustc 1.90.0
;; ships (a CI job of its own; scheme/chains/r4.scm continues to rustc).
;;   ruix build scheme/chains/r4-llvm.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(module (declarations rust-bootstrap)
        (root "mrustc-0.12.0" "out")
        (root "llvm-rust-1.90.0" "out"))

;; can-you-hear-me's cyhm on the source-built Rust (scheme/lib/cyhm.scm).
;;   ruix build scheme/chains/cyhm.scm --store DIR
(import "../lib/rust-bootstrap.scm")
(import "../lib/cyhm.scm")
(module (declarations rust-bootstrap cyhm)
        (root "cyhm-1.0.0" "out"))

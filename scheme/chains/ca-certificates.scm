;; Mozilla's CA certificates (scheme/lib/ca-certificates.scm).
;;   ruix build scheme/chains/ca-certificates.scm --store DIR
(import "../lib/ca-certificates.scm")
(import "../lib/tools-x86_64.scm")
(module (declarations tools-x86_64 ca-certificates)
        (root "ca-certificates-2026-12-03" "out"))

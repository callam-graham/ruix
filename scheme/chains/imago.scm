;; imago's server and importer on the source-built Rust, and its web
;; interface (scheme/lib/imago.scm).
;;   ruix build scheme/chains/imago.scm --store DIR
(import "../lib/imago.scm")
(module imago
        (root "imago-0.1.0" "out")
        (root "imago-web-0.1.0" "out"))

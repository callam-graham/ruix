;; selah's server on the source-built Rust, and its web interface
;; (scheme/lib/selah.scm).
;;   ruix build scheme/chains/selah.scm --store DIR
(import "../lib/selah.scm")
(module selah
        (root "selah-0.1.0" "out")
        (root "selah-web-0.1.0" "out"))

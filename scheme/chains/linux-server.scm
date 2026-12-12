;; The server kernel (Phase 22, scheme/lib/linux-server.scm).
;;   ruix build scheme/chains/linux-server.scm --store DIR
(import "../lib/linux-server.scm")
(module linux-server
        (root "linux-6.12.121-server" "out"))

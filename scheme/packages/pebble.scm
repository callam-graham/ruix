;; Pebble, Let's Encrypt's small ACME test server, for testing ruix-acme
;; (Phase 22) against a real ACME implementation offline. Not for
;; production: it forgets everything on restart and issues from a fresh
;; random root each time. Its test configuration and the minica
;; certificates its HTTPS listener uses are installed in share/pebble.
;;   ruix build scheme/packages/pebble.scm --store DIR
(import "../lib/go-build-system.scm")
(import "../lib/pebble-go-modules.scm")

(define pebble
  (go-package "pebble-2.10.3" "pebble-2.10.3.tar.gz"
              "72917977cea0773a1e34ef7bf944db5d6f2917df86c636faf29becfb8cfd4456"
              (list "https://github.com/letsencrypt/pebble/archive/refs/tags/v2.10.3.tar.gz")
              pebble-go-modules
              (go-packages "./cmd/pebble")
              (post-install-commands
               "mkdir -p \"${PREFIX}/share/pebble\" && cp -R test/certs test/config \"${PREFIX}/share/pebble/\"")))

(module pebble
        (root "pebble-2.10.3" "out"))

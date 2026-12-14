;; selah 0.1.0, a media server for a homelab (films, TV, music, home videos,
;; audiobooks), from github.com/callam-graham/selah:
;; - selah-0.1.0: bin/selah-server, built with cargo-package from the tag's
;;   GitHub archive, statically linked against musl, its tests run in the
;;   build. Its database (SurrealDB on SurrealKV) is embedded.
;; - selah-web-0.1.0: the web interface (in its directory selah-web-0.1.0),
;;   WebAssembly built by selah's CI from the same tag and attached to its
;;   release. ruix has no wasm32-unknown-unknown target, wasm-bindgen or
;;   Trunk yet (roadmap, "What the apps need"), so it is not built here.
;; The hashes are of both as downloaded on 2026-12-14; the second is also in
;; the release's SHA256SUMS.
;;
;; Its crates (selah-crates.scm, `ruix import crates`) are pinned from the
;; tag's Cargo.lock. Check with
;;   ruix lint --cve --cargo-lock <its Cargo.lock> --baseline security/selah-advisories.txt
;; Three advisories have no compatible fix; the crates are in the lock file
;; but not in this build (the baseline file gives the details).
;;
;; The HTTP client refuses to start without CA certificates, also in tests
;; that use no network, so the build has ca-certificates as the service does.
;; Service type: scheme/lib/services/selah.scm.
(import "build-system.scm")
(import "ca-certificates.scm")
(import "selah-crates.scm")

(define selah-package "selah-0.1.0")
(define selah-web-package "selah-web-0.1.0")
(define selah-certificates (string-append "ca-certificates-" ca-certificates-date))

(define selah
  (declarations
   ca-certificates
   (cargo-package selah-package "selah-0.1.0.tar.gz"
                  "7a75fdf5a634194960987064cf9ee90a8d345710e0063f5df7bd1bd8a2537e7a"
                  (list "https://github.com/callam-graham/selah/archive/refs/tags/v0.1.0.tar.gz")
                  selah-crates
                  (build-inputs selah-certificates)
                  (build-environment
                   (environment "SSL_CERT_FILE"
                                (string-append "@input:" selah-certificates
                                               "/etc/ssl/certs/ca-certificates.crt")))
                  ;; Not the doc tests: R4's Rust has no rustdoc (there are none).
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (cargo-install-paths "crates/server"))
   (source "selah-web-0.1.0.tar.gz" "d9dfc6693b058f20205b0e36c10174364f500e3749da07eca97ec94aca40e758"
           (list "https://github.com/callam-graham/selah/releases/download/v0.1.0/selah-web-0.1.0.tar.gz")
           "binary")
   (unpack selah-web-package ruix-system "selah-web-0.1.0.tar.gz" "tar.gz")))

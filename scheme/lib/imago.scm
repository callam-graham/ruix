;; imago 0.1.0, a private photo library for a homelab, from
;; github.com/callam-graham/imago:
;; - imago-0.1.0: bin/imago-server, and bin/imago-import, which copies an
;;   Immich library to it. Built with cargo-package from the tag's GitHub
;;   archive, statically linked against musl, their tests run in the build.
;;   The database (SurrealDB on SurrealKV) is embedded; HEIC, H.264 and H.265
;;   are decoded by Rust libraries.
;; - imago-web-0.1.0: the web interface (in its directory imago-web-0.1.0),
;;   WebAssembly built by imago's CI from the same tag and attached to its
;;   release, as selah's (selah.scm says why).
;; The hashes are of both as downloaded on 2026-12-23; the second is also in
;; the release's SHA256SUMS.
;;
;; Its crates (imago-crates.scm, `ruix import crates`) are pinned from the
;; tag's Cargo.lock. Check with
;;   ruix lint --cve --cargo-lock <its Cargo.lock> --baseline security/imago-advisories.txt
;; Three advisories have no compatible fix; the crates are in the lock file
;; but not in this build (the baseline file gives the details).
;;
;; The importer's HTTP client refuses to start without CA certificates, also
;; in tests that use no network, so the build has ca-certificates.
;; Service type: scheme/lib/services/imago.scm.
(import "build-system.scm")
(import "ca-certificates.scm")
(import "imago-crates.scm")

(define imago-package "imago-0.1.0")
(define imago-web-package "imago-web-0.1.0")
(define imago-certificates (string-append "ca-certificates-" ca-certificates-date))

(define imago
  (declarations
   ca-certificates
   (cargo-package imago-package "imago-0.1.0.tar.gz"
                  "7938b356e448fd0c5d77a7db9a5b50e00e4971b64a236cff495d66c3982c54f0"
                  (list "https://github.com/callam-graham/imago/archive/refs/tags/v0.1.0.tar.gz")
                  imago-crates
                  (build-inputs imago-certificates)
                  (build-environment
                   (environment "SSL_CERT_FILE"
                                (string-append "@input:" imago-certificates
                                               "/etc/ssl/certs/ca-certificates.crt")))
                  ;; Not the doc tests: R4's Rust has no rustdoc (there are none).
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (cargo-install-paths "crates/server" "crates/import"))
   (source "imago-web-0.1.0.tar.gz" "cde53cc92fcdcf243ea6b0f2ced3729ba1813284946972da30c47efcdbab6f5a"
           (list "https://github.com/callam-graham/imago/releases/download/v0.1.0/imago-web-0.1.0.tar.gz")
           "binary")
   (unpack imago-web-package ruix-system "imago-web-0.1.0.tar.gz" "tar.gz")))

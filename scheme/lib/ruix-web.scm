;; ruix-web (Phase 22): ruix's reverse proxy (bin/ruix-proxy) and ACME
;; client (bin/ruix-acme), built with cargo-package from a pinned ruix
;; commit (GitHub's archive), statically linked against musl, their tests
;; run in the build. As with ruix-self.scm, the commit trails the recipes:
;; update it, its hash and ruix-web-crates.scm (`ruix import crates`
;; after `ruix lint --cve --cargo-lock`) together.
;; Service types: scheme/lib/services/web.scm.
(import "build-system.scm")
(import "ruix-web-crates.scm")

(include-text redirect-fix "bash/ruix-web-redirect.patch")
(define ruix-web-commit "8e114c9a13ea999cb7b12b983a7d30fb516c9a11")

(define ruix-web
  (declarations
   (cargo-package "ruix-web-0.1.0" (string-append "ruix-" ruix-web-commit ".tar.gz")
                  "5bd2f78e9604a479151557f5b0308e819d4b28802323f4882640a25041a31e0c"
                  (list (string-append "https://github.com/callam-graham/ruix/archive/"
                                       ruix-web-commit ".tar.gz"))
                  ruix-web-crates
                  (source-directory (string-append "ruix-" ruix-web-commit))
                  ;; The repository's records name store paths, which an
                  ;; unpacked source tree in the store may not.
                  (unpack-in-build)
                  (patches redirect-fix)
                  (cargo-packages "ruix-proxy" "ruix-acme")
                  ;; Not the doc tests: R4's Rust has no rustdoc (there are none).
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (cargo-install-paths "crates/proxy" "crates/acme"))
   (security-identity "ruix-web-0.1.0" "cpe:2.3:a:ruix:ruix-web:0.1.0")))

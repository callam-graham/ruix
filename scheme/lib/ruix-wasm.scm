;; ruix-wasm (Phase 23): ruix's WebAssembly runner (bin/ruix-wasm, embedding
;; Wasmtime), built with cargo-package from a pinned ruix commit, statically
;; linked against musl, its tests run in the build (those building
;; components skip themselves: R4's Rust has no wasm32-wasip2 target). As
;; with ruix-web.scm, update the commit, its hash and ruix-wasm-crates.scm
;; together. Service type: scheme/lib/services/wasm.scm.
(import "build-system.scm")
(import "ruix-wasm-crates.scm")

(define ruix-wasm-commit "3d6fd8a6a6b20d8b035ce1bf99bd42c93d35c20b")
(define ruix-wasm-package "ruix-wasm-0.1.0")

(define ruix-wasm
  (declarations
   (cargo-package ruix-wasm-package (string-append "ruix-" ruix-wasm-commit ".tar.gz")
                  "67478d34bb6bfabecac46a515e121a02aa33628481f9b2f8f303d975caeb6b9a"
                  (list (string-append "https://github.com/callam-graham/ruix/archive/"
                                       ruix-wasm-commit ".tar.gz"))
                  ruix-wasm-crates
                  (source-directory (string-append "ruix-" ruix-wasm-commit))
                  ;; The repository's records name store paths.
                  (unpack-in-build)
                  (cargo-packages "ruix-wasm")
                  ;; Not the doc tests: R4's Rust has no rustdoc (there are none).
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (cargo-install-paths "crates/wasm"))
   (security-identity ruix-wasm-package "cpe:2.3:a:ruix:ruix-wasm:0.1.0")))

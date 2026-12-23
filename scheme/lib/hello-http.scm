;; hello-http, the worked example of wasm-component-package
;; (wasm-build-system.scm): ruix-wasm's test component (a wasi:http handler,
;; crates/wasm/tests/components/hello-http in the ruix repository at the
;; commit ruix-wasm.scm pins), built for wasm32-wasip2 by ruix's own
;; WebAssembly toolchain. The Phase 23 gate serves it with wasm-service-type
;; behind the reverse proxy. Entry module: scheme/packages/hello-http.scm.
(import "wasm-build-system.scm")
(import "hello-http-crates.scm")

(define hello-http
  (wasm-component-package "hello-http-0.1.0" (string-append "ruix-" ruix-wasm-commit ".tar.gz")
                          "67478d34bb6bfabecac46a515e121a02aa33628481f9b2f8f303d975caeb6b9a"
                          (list (string-append "https://github.com/callam-graham/ruix/archive/"
                                               ruix-wasm-commit ".tar.gz"))
                          hello-http-crates
                          (source-directory (string-append "ruix-" ruix-wasm-commit
                                                           "/crates/wasm/tests/components/hello-http"))
                          (unpack-in-build)))

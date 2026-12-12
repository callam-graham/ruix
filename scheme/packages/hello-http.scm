;; hello-http, the worked example of wasm-component-package
;; (wasm-build-system.scm): ruix-wasm's test component (a wasi:http handler,
;; crates/wasm/tests/components/hello-http in the ruix repository at the
;; commit ruix-wasm.scm pins), built for wasm32-wasip2 by ruix's own
;; WebAssembly toolchain. The Phase 23 gate serves it with wasm-service-type
;; behind the reverse proxy.
;;   ruix build scheme/packages/hello-http.scm --store DIR
(import "../lib/wasm-build-system.scm")
(import "../lib/hello-http-crates.scm")

(define hello-http
  (wasm-component-package "hello-http-0.1.0" (string-append "ruix-" ruix-wasm-commit ".tar.gz")
                          "2d4199b56d1fbdebe03e4f733a8a94b20d56c7d0b28b6a378e459115ace7585d"
                          (list (string-append "https://github.com/callam-graham/ruix/archive/"
                                               ruix-wasm-commit ".tar.gz"))
                          hello-http-crates
                          (source-directory (string-append "ruix-" ruix-wasm-commit
                                                           "/crates/wasm/tests/components/hello-http"))
                          (unpack-in-build)))

(module (declarations hello-http)
        (root "hello-http-0.1.0" "out"))

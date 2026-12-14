;; hello-http, the worked example of wasm-component-package: a wasi:http
;; component built by ruix's own WebAssembly toolchain (the definition is
;; in scheme/lib/hello-http.scm, so systems can import it).
;;   ruix build scheme/packages/hello-http.scm --store DIR
(import "../lib/hello-http.scm")

(module (declarations hello-http)
        (root "hello-http-0.1.0" "out"))

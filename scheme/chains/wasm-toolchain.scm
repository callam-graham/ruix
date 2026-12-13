;; The WebAssembly toolchain (Phase 23, scheme/lib/wasm-toolchain.scm).
;;   ruix build scheme/chains/wasm-toolchain.scm --store DIR
(import "../lib/wasm-toolchain.scm")
(module wasm-toolchain
        (root "llvm-wasm-1.98.1" "out")
        (root "wasm-tools-1.244.0" "out")
        (root "wasi-libc-wasi-sdk-33" "out")
        (root "rustc-1.98.1-wasm" "out"))

;; LLVM with the WebAssembly target, clang and lld (Phase 23; the first
;; part of scheme/chains/wasm-toolchain.scm, a CI stage of its own).
;;   ruix build scheme/chains/wasm-llvm.scm --store DIR
(import "../lib/wasm-toolchain.scm")
(module wasm-toolchain
        (root "llvm-wasm-1.98.1" "out"))

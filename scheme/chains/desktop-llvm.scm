;; LLVM with Clang and the SPIR-V tools for the desktop (Phase 27 step 5;
;; Mesa's llvmpipe and iris, bindgen), a CI stage of its own before
;; scheme/chains/desktop.scm.
;;   ruix build scheme/chains/desktop-llvm.scm --store DIR
(import "../lib/llvm.scm")
(module llvm
        (root "llvm-23.1.8" "out")
        (root "spirv-headers-fb1379425b16" "out")
        (root "spirv-tools-2026.5" "out")
        (root "spirv-llvm-translator-23.1.4" "out"))

;; The WebAssembly toolchain (Phase 23), from R4's sources: LLVM 22 (from
;; rustc 1.98.1's source archive) with the WebAssembly target, clang and
;; lld; wasi-libc (its wasi-sdk-33 tag, as Rust 1.98.1's CI uses) built by
;; that clang, with wasm-tools (wasm-tools.scm) on its PATH; and rustc
;; 1.98.1 again, built by rustc 1.97.1 against that LLVM, with the
;; standard library for wasm32-wasip2 and wasm-component-ld. R4's own
;; LLVM and rustc are unchanged. Components are built with
;; wasm-component-package (wasm-build-system.scm).
(import "rust-bootstrap.scm")
(import "wasm-tools.scm")

(include-text llvm-wasm-1.98.1-sh "bash/llvm-wasm-1.98.1.sh")
(include-text wasi-libc-sh "bash/wasi-libc.sh")
(include-text rustc-wasm-only-sh "bash/rustc-wasm.sh")
(define rustc-wasm-sh (string-append rustc-xpy-sh rustc-wasm-only-sh))

(define wasm-llvm "llvm-wasm-1.98.1")
(define wasm-libc "wasi-libc-wasi-sdk-33")
(define wasm-rustc "rustc-1.98.1-wasm")

(define wasm-toolchain
  (declarations
   rust-bootstrap
   wasm-tools
   (system-step wasm-llvm llvm-wasm-1.98.1-sh (list "rustc-1.98.1-src.tar.xz") "" "" (list)
                (list system-musl "cmake-3.31.10" "python-3.13.18")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                (list))
   ;; GitHub's archive of the tag (wasi-libc publishes no release tarball).
   (source "wasi-libc-wasi-sdk-33.tar.gz"
           "d6ad9eb089fc00b4fe980556125c133406668d23562e32fa273b5c4955eeefc3"
           (list "https://github.com/WebAssembly/wasi-libc/archive/refs/tags/wasi-sdk-33.tar.gz")
           "source")
   (system-step wasm-libc wasi-libc-sh (list "wasi-libc-wasi-sdk-33.tar.gz") "" "" (list)
                (list wasm-llvm "cmake-3.31.10" wasm-tools-package)
                (list (environment "LLVM" (string-append "@input:" wasm-llvm)))
                (list))
   (system-step wasm-rustc rustc-wasm-sh (list "rustc-1.98.1-src.tar.xz") "" "" (list)
                (list system-musl "rustc-1.97.1" wasm-llvm wasm-libc "gcc-13.4.0-shared"
                      "python-3.13.18" "openssl-3.5.10")
                (list (environment "VERSION" "1.98.1")
                      (environment "PREV" "@input:rustc-1.97.1")
                      (environment "LLVM" (string-append "@input:" wasm-llvm))
                      (environment "WASI_LIBC" (string-append "@input:" wasm-libc))
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "OPENSSL" "@input:openssl-3.5.10"))
                system-musl-mounts)))

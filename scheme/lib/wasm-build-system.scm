;; WebAssembly components (Phase 23): wasm-component-package builds a Rust
;; crate for wasm32-wasip2 with the WebAssembly toolchain
;; (wasm-toolchain.scm), offline against its pinned crates, and runs its
;; tests under ruix-wasm. The components are installed in lib/wasm/.
;;
;;   (import "channel:ruix/scheme/lib/wasm-build-system.scm")
;;   (import "my-component-crates.scm")      ; from `ruix import crates`
;;   (define my-component
;;     (wasm-component-package "my-component-1.0" "my-component-1.0.tar.gz"
;;                             "<sha256>" (list "<url>") my-component-crates))
;;
;; Options: those of cargo-package in build-system.scm (patches,
;; prepare-commands, post-install-commands, build-environment,
;; source-directory, without-tests, cargo-flags, cargo-test-flags,
;; unpack-in-build). Run the component with wasm-service-type
;; (services/wasm.scm).
(import "build-system.scm")
(import "wasm-toolchain.scm")
(import "ruix-wasm.scm")

(include-text wasm-build-sh "bash/wasm-build.sh")

(define (wasm-component-package name archive sha256 urls crates . options)
  (let* ((who (string-append "wasm-component-package " name))
         (opts (%check-options who (%options who options)
                               (list "patches" "prepare" "post-install" "build-environment"
                                     "source-directory" "without-tests" "cargo-flags"
                                     "cargo-test-flags" "unpack-in-build"))))
    (declarations
     wasm-toolchain
     ruix-wasm
     (apply declarations (map crate-source crates))
     ((if (equal? (%get opts "unpack-in-build" 0) 1) %build-step-in-place %build-step)
      name archive sha256 urls (%get opts "source-directory" name)
      (string-append cargo-musl-sh build-common-sh wasm-build-sh)
      (append (list system-musl wasm-rustc wasm-llvm "gcc-13.4.0-shared" ruix-wasm-package)
              x86-new-tools)
      (append
       (list (environment "TESTS_NOT_RUN_BECAUSE" (%get opts "without-tests" ""))
             (environment "PREPARE" (%get opts "prepare" ""))
             (environment "POST_INSTALL" (%get opts "post-install" ""))
             (environment "CARGO_FLAGS" (%flags (%get opts "cargo-flags" (list))))
             (environment "CARGO_TEST_FLAGS" (%flags (%get opts "cargo-test-flags" (list))))
             (environment "RUST" (string-append "@input:" wasm-rustc))
             (environment "LLVM" (string-append "@input:" wasm-llvm))
             (environment "RUIX_WASM" (string-append "@input:" ruix-wasm-package))
             (environment "GCC" "@input:gcc-13.4.0-shared")
             (environment "MUSL" (string-append "@input:" system-musl)))
       (%get opts "build-environment" (list)))
      (map crate-file crates)
      (%patch-files (%get opts "patches" (list)))
      system-musl-mounts))))

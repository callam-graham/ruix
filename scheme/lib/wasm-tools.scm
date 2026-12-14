;; wasm-tools 1.244.0, the Bytecode Alliance's command line for WebAssembly
;; modules and components (validate, print, parse, component embed/new/wit,
;; compose, ...), built with cargo-package from its crates.io release (a
;; standalone package: the repository's workspace also holds guest crates
;; with a Git dependency), statically linked against musl.
;;
;; The WebAssembly toolchain needs it: wasi-libc runs `wasm-tools component
;; embed` to add the wasi:cli/command type information to crt1-command.o for
;; wasm32-wasip2, and would otherwise download a prebuilt binary.
;;
;; Its crates (wasm-tools-crates.scm, `ruix import crates`) are pinned from
;; its Cargo.lock with bash/wasm-tools-1.244.0-advisories.patch applied,
;; which moves crossbeam-epoch, serde_json and url to releases fixing their
;; advisories. Check with
;;   ruix lint --cve --cargo-lock <patched Cargo.lock> --baseline security/wasm-tools-advisories.txt
;; One advisory (ruzstd) has no compatible fix; the baseline file explains
;; why it is not reachable.
;;
;; Its tests run in the build: the command-line suite (tests/cli), which
;; runs the built binary on the files in the release, including the
;; component tests (embed, new, wit). Not the tests that compare with
;; tests/snapshots, which the crates.io release leaves out: the .wast
;; files and component-model/gc/core-type.wat.
(import "build-system.scm")
(import "wasm-tools-crates.scm")

(include-text wasm-tools-advisories-patch "bash/wasm-tools-1.244.0-advisories.patch")

(define wasm-tools-package "wasm-tools-1.244.0")

(define wasm-tools
  (declarations
   (cargo-package wasm-tools-package "wasm-tools-1.244.0.tar.gz"
                  "6afb01fc8ca6f535cb1ba5b93cedbbd6e47c0b57dbeace7adf3a44cebf30a669"
                  (list "https://static.crates.io/crates/wasm-tools/wasm-tools-1.244.0.crate")
                  wasm-tools-crates
                  (patches wasm-tools-advisories-patch)
                  (cargo-test-flags "--test" "cli" "--" "--skip" ".wast"
                                    "--skip" "component-model/gc/core-type.wat"))
   (security-identity wasm-tools-package "cpe:2.3:a:bytecodealliance:wasm-tools:1.244.0")))

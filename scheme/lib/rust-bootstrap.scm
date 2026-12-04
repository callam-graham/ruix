;; Phase 7 R4: Rust from source. mrustc 0.12.0 (a C++ Rust compiler that
;; emits C) bootstraps rustc 1.90.0; each later rustc is then built by the
;; previous one, up to the pinned 1.98.1. LLVM is built once from the
;; LLVM 20 tree rustc 1.90.0 ships, and shared by the builds that accept it.
;;
;; Step 1: mrustc and LLVM; step 2: rustc 1.90.0 and cargo by mrustc. mrustc's tag archive and
;; rustc's source are pinned by hash; rustc 1.90.0's source was checked
;; against the Rust release signing key. The later steps follow StageX's
;; musl bootstrap (codeberg.org/stagex/stagex, packages/core/rust): a GCC
;; with shared target libraries for the dynamically linked rustc that
;; mrustc's run_rustc and x.py build, and a musl with 256 thread-local keys
;; for the mrustc-built rustc, which uses more than musl's 128; that rustc
;; is dynamically linked (for dlopen of proc macros) with that musl as its
;; interpreter.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tools-x86_64.scm")
(import "system-x86_64.scm")
(import "python-cmake.scm")

(include-text mrustc-0.12.0-sh "bash/mrustc-0.12.0.sh")
(include-text llvm-rust-1.90.0-sh "bash/llvm-rust-1.90.0.sh")
(include-text rustc-1.90.0-mrustc-sh "bash/rustc-1.90.0-mrustc.sh")
(include-text gcc-13.4.0-shared-sh "bash/gcc-13.4.0-shared.sh")
(include-text rustc-1.90.0-run-sh "bash/rustc-1.90.0-run.sh")

;; The system musl with PTHREAD_KEYS_MAX 256 (glibc's value) instead of
;; 128, as StageX does: the rustc mrustc builds runs out of thread-local
;; keys ("ran out of TLS keys", mrustc issue #388). Only that rustc uses
;; it, as its C library and program interpreter (it is dynamically linked,
;; so that it can load proc macros); rustc builds by rustc do not need it.
(define rust-musl "musl-1.2.5-keys256")
(define rust-musl-sh
  (string-append
   musl-1.2.5-system-sh
   "
# musl-1.2.5-keys256: the system musl with 256 thread-local keys.
src_prepare() {
    sed -i -E 's/^#define PTHREAD_KEYS_MAX[ ]+128$/#define PTHREAD_KEYS_MAX 256/' include/limits.h
    grep -q '^#define PTHREAD_KEYS_MAX 256$' include/limits.h
}
"))

(define rust-bootstrap
  (declarations
   python-cmake
   (source "mrustc-0.12.0.tar.gz" "c1ba35f5fc5c4ca2952d9f5526e900dcb6632ea7fd4d71fa58029b3bb563ae56"
           (list "https://github.com/thepowersgang/mrustc/archive/refs/tags/v0.12.0.tar.gz") "source")
   (source "rustc-1.90.0-src.tar.xz" "6bfeaddd90ffda2f063492b092bfed925c4b8c701579baf4b1316e021470daac"
           (list "https://static.rust-lang.org/dist/rustc-1.90.0-src.tar.xz") "source")
   (unpack "mrustc-0.12.0-source" ruix-system "mrustc-0.12.0.tar.gz" "tar.gz")
   (system-step "mrustc-0.12.0" mrustc-0.12.0-sh (list) "mrustc-0.12.0-source" "mrustc-0.12.0" (list)
                (list system-musl "zlib-1.3.2")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "ZLIB" "@input:zlib-1.3.2"))
                (list))
   (system-step "llvm-rust-1.90.0" llvm-rust-1.90.0-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                (list system-musl "cmake-3.31.10" "python-3.13.9")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                (list))
   (system-step rust-musl rust-musl-sh (list "musl-1.2.5.tar.gz") "" "" (list)
                (list "linux-headers-6.12.73")
                (list (environment "LINUX_HEADERS" "@input:linux-headers-6.12.73")) (list))
   ;; perl-5.42.0 configures cargo's vendored OpenSSL.
   (system-step "rustc-1.90.0-mrustc" rustc-1.90.0-mrustc-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                (list rust-musl "gcc-13.4.0-shared" "mrustc-0.12.0" "llvm-rust-1.90.0" "perl-5.42.0"
                      "python-3.13.9")
                (list (environment "MUSL" (string-append "@input:" rust-musl))
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MRUSTC" "@input:mrustc-0.12.0")
                      (environment "LLVM" "@input:llvm-rust-1.90.0"))
                (list))
   (live-bootstrap-shell-step
    "bash-5.2.15" "gcc-13.4.0-shared" "" "ruix.sh" (list)
    (list (generated-file "step/ruix.sh" gcc-13.4.0-shared-sh))
    (append (list system-musl) x86-tools x86-old-tools)
    (append x86-cc-env
            (list (environment "MUSL" (string-append "@input:" system-musl))
                  (environment "STATIC_MUSL" (string-append "@input:" x86-static-musl))
                  (environment "NATIVE_BINUTILS" "@input:binutils-2.43.1")))
    (list (list "gcc-src" "gcc-13.4.0-source") (list "gmp-src" "gmp-6.3.0-source")
          (list "mpfr-src" "mpfr-4.1.1-source") (list "mpc-src" "mpc-1.3.1-source"))
    (list (copy-tree "gcc-src" "gcc-13.4.0" "src/gcc-13.4.0" "writable")
          (copy-tree "gmp-src" "gmp-6.3.0" "src/gmp-6.3.0" "writable")
          (copy-tree "mpfr-src" "mpfr-4.1.1" "src/mpfr-4.1.1" "writable")
          (copy-tree "mpc-src" "mpc-1.3.1" "src/mpc-1.3.1" "writable"))
    ;; The target libraries' configure scripts run dynamically linked
    ;; test programs.
    system-musl-mounts)
   ;; mrustc's run_rustc: the standard library and an optimised,
   ;; dynamically linked rustc 1.90.0, built by the mrustc-built rustc.
   (system-step "rustc-1.90.0-run" rustc-1.90.0-run-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                ;; rust-musl: the mrustc-built rustc's C library and interpreter.
                (list system-musl rust-musl "mrustc-0.12.0" "llvm-rust-1.90.0" "rustc-1.90.0-mrustc"
                      "gcc-13.4.0-shared")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "MRUSTC" "@input:mrustc-0.12.0")
                      (environment "LLVM" "@input:llvm-rust-1.90.0")
                      (environment "RUSTC_M" "@input:rustc-1.90.0-mrustc")
                      (environment "GCC" "@input:gcc-13.4.0-shared"))
                system-musl-mounts)))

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
(include-text llvm-rust-1.98.1-sh "bash/llvm-rust-1.98.1.sh")
(include-text rustc-1.90.0-mrustc-sh "bash/rustc-1.90.0-mrustc.sh")
(include-text gcc-13.4.0-shared-sh "bash/gcc-13.4.0-shared.sh")
(include-text rustc-1.90.0-run-sh "bash/rustc-1.90.0-run.sh")
(include-text rustc-xpy-sh "bash/rustc-xpy.sh")

;; The x.py ladder from rustc 1.90.0 to the pinned 1.98.1: each source
;; archive's SHA-256 matches rust-lang's published hash and its signature
;; verifies against the Rust release signing key
;; (108F 6620 5EAE B0AA A8DD  5E1C 85AB 96E6 FA1B E5FE), checked 2026-12-05.
(define rust-ladder-sources
  (list (list "1.91.1" "66401bb815e236cc6b2aacbbe23b61b286c1fe27a67902e7c0222cfe77b3dbab")
        (list "1.92.0" "ebee170bfe4c4dfc59521a101de651e5534f4dae889756a5c97ca9ea40d0c307")
        (list "1.93.1" "848c9171212c998c069e6979a205a1a44fa3235a463696d62e24701c83596ce0")
        (list "1.94.1" "174fce10ce012317ca995810296d8af199318838180b03d68a853e0f02d4b571")
        (list "1.95.0" "62b67230754da642a264ca0cb9fc08820c54e2ed7b3baba0289876d4cdb48c08")
        (list "1.96.1" "77a6ff3003a4ad0cb00697b043c879e3e1a15d945b1a1f63818903bfc3fa8b98")
        (list "1.97.1" "0ed06fdaffd4722a7702e0b4eebfafc897ab8f513e8e1b247cdd7e5c6df6ded2")
        (list "1.98.1" "be1816e7f6c40abb90245ad6e024bed2a7e88d7dda4561e4d5470207df616b9f")))
(define (rust-ladder-source entry)
  (let ((file (string-append "rustc-" (car entry) "-src.tar.xz")))
    (source file (cadr entry)
            (list (string-append "https://static.rust-lang.org/dist/" file)) "source")))

;; One x.py step: rustc `version` built by the rustc prefix `prev`, linking
;; the LLVM `llvm`; `extra` are further inputs (`prev`'s runtime needs).
(define (rust-xpy version prev llvm extra)
  (system-step (string-append "rustc-" version) rustc-xpy-sh
               (list (string-append "rustc-" version "-src.tar.xz")) "" "" (list)
               (append (list system-musl prev llvm "gcc-13.4.0-shared" "python-3.13.18" "openssl-3.5.10")
                       extra)
               (list (environment "VERSION" version)
                     (environment "PREV" (string-append "@input:" prev))
                     (environment "LLVM" (string-append "@input:" llvm))
                     (environment "GCC" "@input:gcc-13.4.0-shared")
                     (environment "MUSL" (string-append "@input:" system-musl))
                     (environment "OPENSSL" "@input:openssl-3.5.10"))
               system-musl-mounts))

;; The system musl with PTHREAD_KEYS_MAX 256 (glibc's value) instead of
;; 128, as StageX does: the rustc mrustc builds runs out of thread-local
;; keys ("ran out of TLS keys", mrustc issue #388). Only that rustc uses
;; it, as its C library and program interpreter (it is dynamically linked,
;; so that it can load proc macros); rustc builds by rustc do not need it.
(define rust-musl "musl-1.2.6-keys256")
(define rust-musl-sh
  (string-append
   musl-1.2.6-system-sh
   "
# musl-1.2.6-keys256: the system musl with 256 thread-local keys.
src_prepare() {
    patch -p1 < \"${base_dir}/musl-1.2.6-security.patch\"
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
   (apply declarations (map rust-ladder-source rust-ladder-sources))
   (unpack "mrustc-0.12.0-source" ruix-system "mrustc-0.12.0.tar.gz" "tar.gz")
   (system-step "mrustc-0.12.0" mrustc-0.12.0-sh (list) "mrustc-0.12.0-source" "mrustc-0.12.0" (list)
                (list system-musl "zlib-1.4")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "ZLIB" "@input:zlib-1.4"))
                (list))
   (system-step "llvm-rust-1.90.0" llvm-rust-1.90.0-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                (list system-musl "cmake-3.31.10" "python-3.13.18")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                (list))
   (system-step rust-musl rust-musl-sh (list "musl-1.2.6.tar.gz") "" "" (list musl-patch)
                (list "linux-headers-6.12.121")
                (list (environment "LINUX_HEADERS" "@input:linux-headers-6.12.121")) (list))
   ;; perl-5.42.3 configures cargo's vendored OpenSSL.
   (system-step "rustc-1.90.0-mrustc" rustc-1.90.0-mrustc-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                (list rust-musl "gcc-13.4.0-shared" "mrustc-0.12.0" "llvm-rust-1.90.0" "perl-5.42.3"
                      "python-3.13.18")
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
                system-musl-mounts)
   ;; The ladder. LLVM 20 serves 1.91.1 to 1.95.0 (their minimum is 19
   ;; or 20); 1.90.0's cargo is the mrustc-built one, which runs on the
   ;; 256-key musl.
   (rust-xpy "1.91.1" "rustc-1.90.0-run" "llvm-rust-1.90.0" (list rust-musl))
   (rust-xpy "1.92.0" "rustc-1.91.1" "llvm-rust-1.90.0" (list))
   (rust-xpy "1.93.1" "rustc-1.92.0" "llvm-rust-1.90.0" (list))
   (rust-xpy "1.94.1" "rustc-1.93.1" "llvm-rust-1.90.0" (list))
   (rust-xpy "1.95.0" "rustc-1.94.1" "llvm-rust-1.90.0" (list))
   ;; 1.96.1 and later need LLVM 21 or later: the LLVM 22 of 1.98.1.
   (system-step "llvm-rust-1.98.1" llvm-rust-1.98.1-sh (list "rustc-1.98.1-src.tar.xz") "" "" (list)
                (list system-musl "cmake-3.31.10" "python-3.13.18")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                (list))
   (rust-xpy "1.96.1" "rustc-1.95.0" "llvm-rust-1.98.1" (list))
   (rust-xpy "1.97.1" "rustc-1.96.1" "llvm-rust-1.98.1" (list))
   (rust-xpy "1.98.1" "rustc-1.97.1" "llvm-rust-1.98.1" (list))))

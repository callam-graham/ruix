;; Phase 7 R4: Rust from source. mrustc 0.12.0 (a C++ Rust compiler that
;; emits C) bootstraps rustc 1.90.0; each later rustc is then built by the
;; previous one, up to the pinned 1.98.1. LLVM is built once from the
;; LLVM 20 tree rustc 1.90.0 ships, and shared by the builds that accept it.
;;
;; Step 1: mrustc and LLVM; step 2: rustc 1.90.0 and cargo by mrustc. mrustc's tag archive and
;; rustc's source are pinned by hash; rustc 1.90.0's source was checked
;; against the Rust release signing key.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tools-x86_64.scm")
(import "system-x86_64.scm")
(import "python-cmake.scm")

(include-text mrustc-0.12.0-sh "bash/mrustc-0.12.0.sh")
(include-text llvm-rust-1.90.0-sh "bash/llvm-rust-1.90.0.sh")
(include-text rustc-1.90.0-mrustc-sh "bash/rustc-1.90.0-mrustc.sh")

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
   ;; perl-5.42.0 configures cargo's vendored OpenSSL.
   (system-step "rustc-1.90.0-mrustc" rustc-1.90.0-mrustc-sh (list "rustc-1.90.0-src.tar.xz") "" "" (list)
                (list system-musl "mrustc-0.12.0" "llvm-rust-1.90.0" "perl-5.42.0" "python-3.13.9")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "MRUSTC" "@input:mrustc-0.12.0")
                      (environment "LLVM" "@input:llvm-rust-1.90.0"))
                (list))))

;; Phase 7 R3: Python and CMake from source on the R2 toolchain, for the
;; Rust build (R4): Python 3.13.9 replaces the python-build-standalone
;; runtime Rust's x.py used, CMake 3.31.10 builds LLVM. Perl 5.42.0 is
;; already built (scheme/lib/tools-x86_64.scm). Both are static, like the
;; other build tools. Release tarballs' pregenerated files are used as
;; shipped, under the R3 policy in docs/phase7-bootstrap.md. Python's
;; signature was checked against Thomas Wouters' key, and CMake's against
;; Brad King's signed SHA-256 list.
(import "platform.scm")
(import "tools-x86_64.scm")
(import "system-x86_64.scm")

(include-text python-3.13.9-sh "bash/python-3.13.9.sh")
(include-text cmake-3.31.10-sh "bash/cmake-3.31.10.sh")

(define python-cmake
  (declarations
   system-x86_64
   (x86-package "python-3.13.9" "Python-3.13.9.tar.xz"
                "ed5ef34cda36cfa2f3a340f07cac7e7814f91c7f3c411f6d3562323a866c5c66"
                (list "https://www.python.org/ftp/python/3.13.9/Python-3.13.9.tar.xz") "tar.xz"
                "Python-3.13.9" python-3.13.9-sh
                (cons "zlib-1.3.2" x86-new-tools)
                (list (environment "ZLIB" "@input:zlib-1.3.2")
                      (environment "XZ" "@input:xz-5.6.4")
                      (environment "BZIP2" "@input:bzip2-1.0.8-x86_64")))
   (x86-package "cmake-3.31.10" "cmake-3.31.10.tar.gz"
                "cf06fadfd6d41fa8e1ade5099e54976d1d844fd1487ab99942341f91b13d3e29"
                (list "https://github.com/Kitware/CMake/releases/download/v3.31.10/cmake-3.31.10.tar.gz")
                "tar.gz" "cmake-3.31.10" cmake-3.31.10-sh (cons system-musl x86-new-tools)
                (list (environment "MUSL" (string-append "@input:" system-musl))))))

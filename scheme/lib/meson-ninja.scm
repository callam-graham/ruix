;; Ninja 1.13.2 and Meson 1.12.1, the tools of meson-package
;; (build-system.scm, Phase 21). Ninja is built by its own bootstrap
;; script (configure.py --bootstrap, no Ninja or CMake needed) with
;; R2.12's GCC, statically against musl, like CMake (python-cmake.scm);
;; its source is GitHub's archive of the v1.13.2 tag. Meson is Python and
;; runs on R3's Python 3.13.18; the release tarball's signature was checked
;; against Jussi Pakkanen's key (RSA 19E2D6D9B46D8DAA6288F877C24E631BABB1FE70).
(import "platform.scm")
(import "tools-x86_64.scm")
(import "system-x86_64.scm")
(import "python-cmake.scm")

(include-text ninja-1.13.2-sh "bash/ninja-1.13.2.sh")
(include-text meson-1.12.1-sh "bash/meson-1.12.1.sh")

(define ninja-package-name "ninja-1.13.2")
(define meson-package-name "meson-1.12.1")

(define meson-ninja
  (declarations
   python-cmake
   (x86-package ninja-package-name "ninja-1.13.2.tar.gz"
                "974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17"
                (list "https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz")
                "tar.gz" "ninja-1.13.2" ninja-1.13.2-sh
                (append (list system-musl "python-3.13.18") x86-new-tools)
                (list (environment "MUSL" (string-append "@input:" system-musl))))
   (x86-package meson-package-name "meson-1.12.1.tar.gz"
                "ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743"
                (list "https://github.com/mesonbuild/meson/releases/download/1.12.1/meson-1.12.1.tar.gz")
                "tar.gz" "meson-1.12.1" meson-1.12.1-sh
                (cons "python-3.13.18" x86-new-tools)
                (list (environment "PYTHON" "@input:python-3.13.18")))))

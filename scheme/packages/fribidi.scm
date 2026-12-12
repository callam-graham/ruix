;; GNU FriBidi, the worked example of meson-package (build-system.scm): a
;; C library built with Meson and Ninja, its tests run by meson test in
;; the build, linked dynamically against glibc.
;;   ruix build scheme/packages/fribidi.scm --store DIR
;; FriBidi publishes no checksum; the hash is of the release archive as
;; GitHub served it (2026-12-11).
(import "../lib/build-system.scm")

(define fribidi
  (meson-package "fribidi-1.0.18" "fribidi-1.0.18.tar.xz"
                 "1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f"
                 (list "https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz")
                 ;; The documentation needs c2man.
                 (configure-flags "-Ddocs=false")))

(module fribidi
        (root "fribidi-1.0.18" "out"))

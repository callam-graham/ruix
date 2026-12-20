;; X11's client libraries (Phase 27 step 5), against glibc: what Mesa's
;; GLX and X11 EGL (OpenGL for X programs under Xwayland) and Xwayland
;; itself need. Xwayland: scheme/lib/xwayland.scm.
;;
;; - xorgproto and xtrans (headers), libXau, xcb-proto (with its Python
;;   generator, xcbgen) and libxcb, libX11, libXext, libXfixes, libXxf86vm
;;   and libxshmfence.
;; - libX11 also installs X11's locale data (share/X11/locale), whose
;;   Compose tables libxkbcommon reads for dead keys and compose sequences
;;   (graphics.scm).
;;
;; Archives as x.org's release directories served them (2026-12-20).
(import "build-system.scm")
(import "pkgconf.scm")

(define xorgproto-package "xorgproto-2026.1")
(define xtrans-package "xtrans-1.6.0")
(define libxau-package "libXau-1.0.12")
(define xcb-proto-package "xcb-proto-1.17.0")
(define libxcb-package "libxcb-1.17.0")
(define libx11-package "libX11-1.8.14")
(define libxext-package "libXext-1.3.7")
(define libxfixes-package "libXfixes-6.0.2")
(define libxxf86vm-package "libXxf86vm-1.1.7")
(define libxshmfence-package "libxshmfence-1.3.3")

;; What each package's .pc files require.
(define %x11-requires
  (list (list libxau-package xorgproto-package)
        (list libxcb-package libxau-package)
        (list libx11-package xorgproto-package libxcb-package)
        (list libxext-package libx11-package xorgproto-package)
        (list libxfixes-package libx11-package xorgproto-package)
        (list libxxf86vm-package libx11-package libxext-package xorgproto-package)))
(define (x11-inputs . names) (pkg-config-inputs %x11-requires names))

(define (%x11-url dir file)
  (list (string-append "https://www.x.org/releases/individual/" dir "/" file)))

(define x11
  (declarations
   pkgconf
   (security-identity libx11-package "cpe:2.3:a:x.org:libx11:1.8.14")
   (security-identity libxcb-package "cpe:2.3:a:x.org:libxcb:1.17.0")
   (security-identity libxext-package "cpe:2.3:a:x.org:libxext:1.3.7")
   (security-identity libxfixes-package "cpe:2.3:a:x.org:libxfixes:6.0.2")
   (meson-package xorgproto-package "xorgproto-2026.1.tar.xz"
                  "f9bfe4a9ed8c8ab9d2a3b0d49797f046052dadd06b7a8b45dbffaffb137e8290"
                  (%x11-url "proto" "xorgproto-2026.1.tar.xz")
                  (configure-flags "-Dlegacy=false"))
   (gnu-package xtrans-package "xtrans-1.6.0.tar.xz"
                "faafea166bf2451a173d9d593352940ec6404145c5d1da5c213423ce4d359e92"
                (%x11-url "lib" "xtrans-1.6.0.tar.xz")
                (configure-flags "--disable-docs"))
   (gnu-package libxau-package "libXau-1.0.12.tar.xz"
                "74d0e4dfa3d39ad8939e99bda37f5967aba528211076828464d2777d477fc0fb"
                (%x11-url "lib" "libXau-1.0.12.tar.xz")
                (apply build-inputs (x11-inputs xorgproto-package))
                (configure-flags "--disable-static"))
   ;; XML protocol descriptions and xcbgen, libxcb's generator (Python).
   (gnu-package xcb-proto-package "xcb-proto-1.17.0.tar.xz"
                "2c1bacd2110f4799f74de6ebb714b94cf6f80fb112316b1219480fd22562148c"
                (%x11-url "proto" "xcb-proto-1.17.0.tar.xz")
                (build-inputs "python-3.13.18"))
   (gnu-package libxcb-package "libxcb-1.17.0.tar.xz"
                "599ebf9996710fea71622e6e184f3a8ad5b43d0e5fa8c4e407123c88a59a6d55"
                (%x11-url "lib" "libxcb-1.17.0.tar.xz")
                (apply build-inputs (append (x11-inputs xcb-proto-package libxau-package)
                                            (list "python-3.13.18")))
                (configure-flags "--disable-static" "--without-doxygen" "--disable-devel-docs"))
   (gnu-package libx11-package "libX11-1.8.14.tar.xz"
                "bbc78c46217174655c2b32b138ad119f3ac15f50808b4d0b3a2677a4b1afc950"
                (%x11-url "lib" "libX11-1.8.14.tar.xz")
                (apply build-inputs (x11-inputs xorgproto-package xtrans-package libxcb-package))
                (configure-flags "--disable-static" "--disable-specs"))
   (gnu-package libxext-package "libXext-1.3.7.tar.xz"
                "6c643c7035cdacf67afd68f25d01b90ef889d546c9fcd7c0adf7c2cf91e3a32d"
                (%x11-url "lib" "libXext-1.3.7.tar.xz")
                (apply build-inputs (x11-inputs libx11-package))
                (configure-flags "--disable-static" "--disable-specs"))
   (gnu-package libxfixes-package "libXfixes-6.0.2.tar.xz"
                "39f115d72d9c5f8111e4684164d3d68cc1fd21f9b27ff2401b08fddfc0f409ba"
                (%x11-url "lib" "libXfixes-6.0.2.tar.xz")
                (apply build-inputs (x11-inputs libx11-package))
                (configure-flags "--disable-static"))
   (gnu-package libxxf86vm-package "libXxf86vm-1.1.7.tar.xz"
                "ae50c0f669e0af5a67cc4cd0f54f21d64a64d2660af883e80e95d3fe51b945d8"
                (%x11-url "lib" "libXxf86vm-1.1.7.tar.xz")
                (apply build-inputs (x11-inputs libxext-package))
                (configure-flags "--disable-static"))
   (gnu-package libxshmfence-package "libxshmfence-1.3.3.tar.xz"
                "d4a4df096aba96fea02c029ee3a44e11a47eb7f7213c1a729be83e85ec3fde10"
                (%x11-url "lib" "libxshmfence-1.3.3.tar.xz")
                (apply build-inputs (x11-inputs xorgproto-package))
                (configure-flags "--disable-static"))))

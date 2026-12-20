;; Xwayland, the X server for X11 programs on a Wayland desktop (Phase 27
;; step 5), against glibc. niri runs X programs through
;; xwayland-satellite (scheme/lib/session.scm), which starts Xwayland when
;; an X program connects. X's client libraries: scheme/lib/x11.scm.
;;
;; - Xwayland 26.1 with glamor (X rendering with OpenGL through libepoxy
;;   and Mesa's EGL and GBM), DRI3 (direct rendering for X programs) and
;;   its keymaps compiled by xkbcomp from xkeyboard-config's data
;;   (share/X11/xkb). Compiled keymaps are written to /tmp: Xwayland's
;;   output directory, /var/lib/xkb, does not exist on ruix systems.
;; - libxkbfile and xkbcomp; libfontenc and libXfont2 (X's core fonts,
;;   which Xwayland needs as a library); libxcvt; libepoxy.
;; - xcb-util, xcb-util-renderutil, xcb-util-image and xcb-util-cursor:
;;   xwayland-satellite draws X cursors with them.
;;
;; Archives as served (2026-12-20): x.org's release directories,
;; xcb.freedesktop.org, and download.gnome.org for libepoxy.
(import "text.scm")

(define libxkbfile-package "libxkbfile-1.2.0")
(define xkbcomp-package "xkbcomp-1.5.0")
(define libfontenc-package "libfontenc-1.1.10")
(define libxfont2-package "libXfont2-2.0.10")
(define libxcvt-package "libxcvt-0.1.3")
(define libepoxy-package "libepoxy-1.5.10")
(define xwayland-package "xwayland-26.1.0")
(define xcb-util-package "xcb-util-0.4.1")
(define xcb-util-renderutil-package "xcb-util-renderutil-0.3.10")
(define xcb-util-image-package "xcb-util-image-0.4.1")
(define xcb-util-cursor-package "xcb-util-cursor-0.1.6")

(define %xwayland-requires
  (append %text-requires
          (list (list libxkbfile-package libx11-package)
                (list libfontenc-package "zlib-1.4-gnu" xorgproto-package)
                (list libxfont2-package freetype-package libfontenc-package "zlib-1.4-gnu"
                      xorgproto-package)
                (list libepoxy-package mesa-package)
                (list xcb-util-package libxcb-package)
                (list xcb-util-renderutil-package libxcb-package)
                (list xcb-util-image-package xcb-util-package libxcb-package)
                (list xcb-util-cursor-package xcb-util-renderutil-package xcb-util-image-package
                      libxcb-package))))
(define (xwayland-inputs . names) (pkg-config-inputs %xwayland-requires names))

(define (%xcb-url file) (list (string-append "https://xcb.freedesktop.org/dist/" file)))

(define xwayland
  (declarations
   text
   (security-identity xwayland-package "cpe:2.3:a:x.org:xwayland:26.1.0")
   (security-identity libxfont2-package "cpe:2.3:a:x.org:libxfont:2.0.10")
   (meson-package libxkbfile-package "libxkbfile-1.2.0.tar.xz"
                  "7f71884e5faf56fb0e823f3848599cf9b5a9afce51c90982baeb64f635233ebf"
                  (%x11-url "lib" "libxkbfile-1.2.0.tar.xz")
                  (apply build-inputs (xwayland-inputs libx11-package)))
   (meson-package xkbcomp-package "xkbcomp-1.5.0.tar.xz"
                  "2ac31f26600776db6d9cd79b3fcd272263faebac7eb85fb2f33c7141b8486060"
                  (%x11-url "app" "xkbcomp-1.5.0.tar.xz")
                  (apply build-inputs (xwayland-inputs libxkbfile-package xkeyboard-config-package))
                  (configure-flags (string-append "-Dxkb-config-root=@input:" xkeyboard-config-package
                                                  "/share/X11/xkb")))
   (meson-package libfontenc-package "libfontenc-1.1.10.tar.xz"
                  "daa186a49e3cc2b6fc585ca09971351e6f010f618abc6a164eda82e42e4aa4d6"
                  (%x11-url "lib" "libfontenc-1.1.10.tar.xz")
                  (apply build-inputs (xwayland-inputs "zlib-1.4-gnu" xorgproto-package)))
   (gnu-package libxfont2-package "libXfont2-2.0.10.tar.xz"
                "cef1f4ad9cd69f439bb1ac484bdc8f9d7f8e70215b92d8ca86b96e31513e5f9c"
                (%x11-url "lib" "libXfont2-2.0.10.tar.xz")
                (apply build-inputs (xwayland-inputs freetype-package libfontenc-package
                                                     xtrans-package))
                (configure-flags "--disable-static" "--disable-devel-docs"))
   (meson-package libxcvt-package "libxcvt-0.1.3.tar.xz"
                  "a929998a8767de7dfa36d6da4751cdbeef34ed630714f2f4a767b351f2442e01"
                  (%x11-url "lib" "libxcvt-0.1.3.tar.xz"))
   (meson-package libepoxy-package "libepoxy-1.5.10.tar.xz"
                  "072cda4b59dd098bba8c2363a6247299db1fa89411dc221c8b81b8ee8192e623"
                  (list "https://download.gnome.org/sources/libepoxy/1.5/libepoxy-1.5.10.tar.xz")
                  (apply build-inputs (xwayland-inputs mesa-package))
                  (configure-flags "-Degl=yes" "-Dglx=no" "-Dx11=false" "-Ddocs=false"
                                   "-Dtests=false")
                  (without-tests "-Dtests=false: they need a display to make OpenGL contexts on"))
   (meson-package xwayland-package "xwayland-26.1.0.tar.xz"
                  "3ae08c201dd7fcdb6bb4f34a9dda502431b3b4159fa5f7ddc5dd78af43445850"
                  (%x11-url "xserver" "xwayland-26.1.0.tar.xz")
                  (apply build-inputs
                         (xwayland-inputs xorgproto-package xtrans-package libx11-package
                                          libxkbfile-package libxfont2-package libxshmfence-package
                                          pixman-package libxcvt-package libdrm-package mesa-package
                                          libepoxy-package wayland-package wayland-protocols-package
                                          "openssl-3.5.10-gnu" xkbcomp-package
                                          xkeyboard-config-package))
                  (configure-flags "-Dglamor=true" "-Ddri3=true" "-Ddrm=true" "-Dxvfb=false"
                                   "-Dxwayland_ei=false" "-Dlibdecor=false"
                                   "-Dxdmcp=false" "-Dxdm-auth-1=false" "-Dsha1=libcrypto"
                                   "-Dxselinux=false" "-Dsystemd_notify=false" "-Dlibunwind=false"
                                   "-Ddocs=false" "-Ddevel-docs=false" "-Ddtrace=false"
                                   (string-append "-Dxkb_dir=@input:" xkeyboard-config-package
                                                  "/share/X11/xkb")
                                   (string-append "-Dxkb_bin_dir=@input:" xkbcomp-package "/bin")
                                   "-Dxkb_output_dir=/tmp"
                                   "-Ddefault_font_path=built-ins"))
   (gnu-package xcb-util-package "xcb-util-0.4.1.tar.xz"
                "5abe3bbbd8e54f0fa3ec945291b7e8fa8cfd3cccc43718f8758430f94126e512"
                (%xcb-url "xcb-util-0.4.1.tar.xz")
                (apply build-inputs (xwayland-inputs libxcb-package))
                (configure-flags "--disable-static"))
   (gnu-package xcb-util-renderutil-package "xcb-util-renderutil-0.3.10.tar.xz"
                "3e15d4f0e22d8ddbfbb9f5d77db43eacd7a304029bf25a6166cc63caa96d04ba"
                (%xcb-url "xcb-util-renderutil-0.3.10.tar.xz")
                (apply build-inputs (xwayland-inputs libxcb-package))
                (configure-flags "--disable-static"))
   (gnu-package xcb-util-image-package "xcb-util-image-0.4.1.tar.xz"
                "ccad8ee5dadb1271fd4727ad14d9bd77a64e505608766c4e98267d9aede40d3d"
                (%xcb-url "xcb-util-image-0.4.1.tar.xz")
                (apply build-inputs (xwayland-inputs xcb-util-package))
                (configure-flags "--disable-static"))
   (gnu-package xcb-util-cursor-package "xcb-util-cursor-0.1.6.tar.xz"
                "fdeb8bd127873519be5cc70dcd0d3b5d33b667877200f9925a59fdcad8f7a933"
                (%xcb-url "xcb-util-cursor-0.1.6.tar.xz")
                (apply build-inputs (append (xwayland-inputs xcb-util-renderutil-package
                                                             xcb-util-image-package)
                                            (list gperf-package)))
                (configure-flags "--disable-static"))))

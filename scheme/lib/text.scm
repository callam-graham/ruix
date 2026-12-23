;; Text for the desktop (Phase 27): fonts and their rendering, against
;; glibc. niri draws its overlays (the hotkey list, notices) with Pango
;; and cairo; foot and fuzzel use FreeType, HarfBuzz and Fontconfig.
;; Chain entry: scheme/chains/desktop.scm.
;;
;; - libpng, FreeType (without HarfBuzz: HarfBuzz uses it), HarfBuzz,
;;   Fontconfig, PCRE2 and GLib (Pango's), cairo (image surfaces only: no
;;   X11), FriBidi and Pango.
;; - The DejaVu fonts, as their release's TrueType files.
;; - Fontconfig looks for fonts in the system profile
;;   (/ruix/current/profile/share/fonts) and the user's
;;   (~/.local/share/fonts, ~/.fonts), and caches in /var/cache/fontconfig.
;;
;; Archives as their projects' release pages served them (2026-12-19):
;; download.gnome.org for GLib and Pango, savannah for FreeType,
;; SourceForge for libpng, GitHub releases for HarfBuzz, PCRE2, FriBidi and
;; DejaVu, freedesktop.org's GitLab packages for Fontconfig, and
;; cairographics.org for cairo. gperf (Fontconfig's) by its signature
;; from Bruno Haible (E0FFBD975397F77A32AB76ECB6301D9E1BBEAC08), checked
;; 2026-12-19.
(import "graphics.scm")

(include-text glib-tools-sh "bash/glib-tools.sh")

(define libpng-package "libpng-1.6.59")
(define freetype-package "freetype-2.15.0")
(define harfbuzz-package "harfbuzz-15.2.0")
(define fontconfig-package "fontconfig-2.18.4")
(define gperf-package "gperf-3.3")
(define pcre2-package "pcre2-10.50")
(define glib-package "glib-2.90.3")
(define glib-tools-package "glib-tools-2.90.3")
(define cairo-package "cairo-1.18.6")
(define fribidi-package "fribidi-1.0.18")
(define pango-package "pango-1.58.3")
(define dejavu-fonts-package "font-dejavu-2.37")

(define %text-requires
  (append %graphics-requires
          (list (list libpng-package "zlib-1.4-gnu")
                (list freetype-package "zlib-1.4-gnu" libpng-package)
                (list glib-package pcre2-package "libffi-3.8.3" "zlib-1.4-gnu" glib-tools-package)
                (list harfbuzz-package freetype-package glib-package)
                (list fontconfig-package freetype-package expat-package)
                (list cairo-package pixman-package freetype-package fontconfig-package libpng-package
                      "zlib-1.4-gnu" glib-package)
                (list pango-package glib-package harfbuzz-package fribidi-package cairo-package
                      fontconfig-package freetype-package))))
(define (text-inputs . names) (pkg-config-inputs %text-requires names))

(define text
  (declarations
   graphics
   (security-identity libpng-package "cpe:2.3:a:libpng:libpng:1.6.59")
   (security-identity freetype-package "cpe:2.3:a:freetype:freetype:2.15.0")
   (security-identity harfbuzz-package "cpe:2.3:a:harfbuzz_project:harfbuzz:15.2.0")
   (security-identity fontconfig-package "cpe:2.3:a:fontconfig_project:fontconfig:2.18.4")
   (security-identity pcre2-package "cpe:2.3:a:pcre:pcre2:10.50")
   (security-identity glib-package "cpe:2.3:a:gnome:glib:2.90.3")
   (security-identity cairo-package "cpe:2.3:a:cairographics:cairo:1.18.6")
   (security-identity pango-package "cpe:2.3:a:gnome:pango:1.58.3")
   (gnu-package libpng-package "libpng-1.6.59.tar.xz"
                "d80dd2a38a37f803cb9b6ac7b14bd6e74ddc3b654780a8380bdf93523fdb4389"
                (list "https://download.sourceforge.net/libpng/libpng-1.6.59.tar.xz"
                      "https://downloads.sourceforge.net/project/libpng/libpng16/1.6.59/libpng-1.6.59.tar.xz")
                (build-inputs "zlib-1.4-gnu")
                (configure-flags "--disable-static"))
   (meson-package freetype-package "freetype-2.15.0.tar.xz"
                  "93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5"
                  (list "https://download.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz")
                  (apply build-inputs (text-inputs libpng-package))
                  (configure-flags "-Dbrotli=disabled" "-Dbzip2=disabled" "-Dharfbuzz=disabled"
                                   "-Dpng=enabled" "-Dzlib=enabled"))
   (gnu-package pcre2-package "pcre2-10.50.tar.bz2"
                "7fab184d17d8f24f52deb4eb3782af7484541913cbc75295c5d292b1cf9e1a1d"
                (list "https://github.com/PCRE2Project/pcre2/releases/download/pcre2-10.50/pcre2-10.50.tar.bz2")
                (configure-flags "--disable-static" "--enable-jit"))
   (meson-package glib-package "glib-2.90.3.tar.xz"
                  "03210c169b2e5f122fd7e12070c7423f4fbf9139cecdeb9c6a11ef4d46773574"
                  (list "https://download.gnome.org/sources/glib/2.90/glib-2.90.3.tar.xz")
                  (apply build-inputs (append (text-inputs pcre2-package "libffi-3.8.3" "zlib-1.4-gnu") (list python-packaging-name)))
                  (configure-flags "-Dtests=false" "-Dnls=disabled" "-Dman-pages=disabled"
                                   "-Ddocumentation=false" "-Dintrospection=disabled"
                                   "-Dlibmount=disabled" "-Dselinux=disabled" "-Dsysprof=disabled"
                                   "-Dlibelf=disabled")
                  (prepare-commands
                   (string-append "export PYTHONPATH=@input:" python-packaging-name
                                  "/lib/python3.13/site-packages"))
                  ;; Its Python scripts go to glib-tools; the .pc files name
                  ;; those by name alone, found on PATH.
                  (post-install-commands
                   (string-append
                    "tools=\"${PREFIX}/share/glib-2.0/tools\"; mkdir -p \"${tools}\"\n"
                    "for t in glib-mkenums glib-genmarshal gdbus-codegen; do\n"
                    "  sed '1s|.*|#!/usr/bin/env python3|' \"${PREFIX}/bin/$t\" > \"${tools}/$t\"; rm \"${PREFIX}/bin/$t\"\n"
                    "done\n"
                    "rm \"${PREFIX}/bin/gtester-report\"\n"
                    "sed -i -E 's#^(glib_mkenums|glib_genmarshal|gdbus_codegen)=.*/#\\1=#' \"${PREFIX}\"/lib/pkgconfig/*.pc\n"
                    "grep -qx glib_mkenums=glib-mkenums \"${PREFIX}/lib/pkgconfig/glib-2.0.pc\""))
                  (without-tests "many of its tests need D-Bus, a mount table and a writable home"))
   (system-step glib-tools-package glib-tools-sh (list) "" "" (list)
                (list glib-package "python-3.13.18")
                (list (environment "GLIB" (string-append "@input:" glib-package))
                      (environment "PYTHON" "@input:python-3.13.18"))
                (list))
   (meson-package harfbuzz-package "harfbuzz-15.2.0.tar.xz"
                  "e2ec49090744383cdbe7df808c1cedaafba06a97be8dc4211fe546ba585f12cb"
                  (list "https://github.com/harfbuzz/harfbuzz/releases/download/15.2.0/harfbuzz-15.2.0.tar.xz")
                  (apply build-inputs (text-inputs freetype-package glib-package))
                  (configure-flags "-Dfreetype=enabled" "-Dglib=enabled" "-Dgobject=disabled"
                                   "-Dcairo=disabled" "-Dchafa=disabled" "-Dicu=disabled"
                                   "-Dgraphite2=disabled" "-Dintrospection=disabled" "-Ddocs=disabled"
                                   "-Dutilities=disabled" "-Dbenchmark=disabled"))
   ;; Fontconfig generates its object hash with it.
   (gnu-package gperf-package "gperf-3.3.tar.gz"
                "fd87e0aba7e43ae054837afd6cd4db03a3f2693deb3619085e6ed9d8d9604ad8"
                (gnu-mirror "gperf/gperf-3.3.tar.gz"))
   (meson-package fontconfig-package "fontconfig-2.18.4.tar.xz"
                  "95013637eff5f81d4871dd16cd098c273264c16d0f9f0b27cc43b81b2794bee3"
                  (list "https://gitlab.freedesktop.org/api/v4/projects/fontconfig%2Ffontconfig/packages/generic/fontconfig/2.18.4/fontconfig-2.18.4.tar.xz")
                  (apply build-inputs (append (text-inputs freetype-package expat-package)
                                              (list gperf-package)))
                  (configure-flags "-Ddoc=disabled" "-Dnls=disabled" "-Dcache-build=disabled"
                                   "-Dtests-bwrap=disabled" "-Dxml-backend=expat"
                                   "-Ddefault-fonts-dirs=/ruix/current/profile/share/fonts"
                                   "-Dcache-dir=/var/cache/fontconfig"))
   (meson-package cairo-package "cairo-1.18.6.tar.xz"
                  "1c767308174337a74694da0f3ec069c271452163a1ef4540964c50c301f157d4"
                  (list "https://www.cairographics.org/releases/cairo-1.18.6.tar.xz")
                  (apply build-inputs (text-inputs pixman-package freetype-package fontconfig-package
                                                   libpng-package glib-package))
                  (configure-flags "-Dxlib=disabled" "-Dxcb=disabled" "-Dxlib-xcb=disabled"
                                   "-Dtests=disabled" "-Dspectre=disabled" "-Dlzo=disabled"
                                   "-Dgtk2-utils=disabled" "-Dsymbol-lookup=disabled")
                  (without-tests "its suite compares renderings with reference images of the fonts it was made with"))
   (meson-package fribidi-package "fribidi-1.0.18.tar.xz"
                  "1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f"
                  (list "https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz")
                  (configure-flags "-Ddocs=false"))
   (meson-package pango-package "pango-1.58.3.tar.xz"
                  "bab2411e28bfa926997be9846761ca67f6eb333f57d3bd6ef27fc576f9a38aac"
                  (list "https://download.gnome.org/sources/pango/1.58/pango-1.58.3.tar.xz")
                  (apply build-inputs (text-inputs glib-package harfbuzz-package fribidi-package cairo-package))
                  (configure-flags "-Dintrospection=disabled" "-Ddocumentation=false"
                                   "-Dman-pages=false" "-Dbuild-testsuite=false"
                                   "-Dbuild-examples=false" "-Dlibthai=disabled" "-Dxft=disabled"
                                   "-Dsysprof=disabled")
                  (without-tests "its suite compares layouts made with particular fonts"))
   ;; TrueType files: no build.
   (gnu-package dejavu-fonts-package "dejavu-fonts-ttf-2.37.tar.bz2"
                "fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7"
                (list "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.tar.bz2")
                (source-directory "dejavu-fonts-ttf-2.37")
                (configure-command
                 "printf 'all:\\ninstall:\\n\\tmkdir -p \"$(PREFIX)/share/fonts/truetype\" \"$(PREFIX)/etc/fonts/conf.d\"\\n\\tcp ttf/*.ttf \"$(PREFIX)/share/fonts/truetype/\"\\n\\tcp fontconfig/*.conf \"$(PREFIX)/etc/fonts/conf.d/\"\\n' > Makefile")
                (without-tests "it is font files only"))))

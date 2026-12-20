;; The desktop session (Phase 27): niri, the terminal, the launcher and
;; the login, against glibc. Service types: scheme/lib/services/desktop.scm.
;; Chain entry: scheme/chains/desktop.scm.
;;
;; - niri 26.04, the scrollable-tiling Wayland compositor: cargo-package
;;   linked against glibc (it loads Mesa's EGL and GBM), with its D-Bus
;;   interfaces (zbus, in Rust) but without its systemd integration and its
;;   screencasting (PipeWire bindings, which need libclang to generate:
;;   later). Smithay comes from the Git commit niri's lock file names, as
;;   GitHub's archive of it (bash/niri-26.04-smithay-path.patch makes it a
;;   path dependency); its other crates are pinned in niri-crates.scm.
;;   niri's default configuration is installed as share/niri/config.kdl.
;;   bash/niri-26.04-software-rendering.patch: niri refuses software
;;   renderers (Mesa's softpipe); NIRI_ALLOW_SOFTWARE_RENDERING=1 accepts
;;   them, for virtual machines whose GPU has no 3D acceleration.
;; - desktop-profile: a system profile with the core profile's programs,
;;   niri, foot, fuzzel and the DejaVu fonts.
;; - foot (the terminal) and fuzzel (the launcher), with fcft and tllist;
;;   scdoc writes fuzzel's manual pages.
;; - Linux-PAM (its configuration is read from /etc/pam.d), libxcrypt
;;   (glibc no longer has crypt()), and greetd 0.10.3 with agreety, its
;;   text greeter.
;;
;; Advisories (`ruix lint --cve --cargo-lock`): bash/niri-26.04-advisories.patch
;; moves crossbeam-epoch to 0.9.20 and serde_json to 1.0.157; quick-xml's
;; fix is a breaking release, so its advisories (slow or memory-hungry
;; parsing of hostile XML) are in security/niri-advisories.txt: niri parses
;; only the Wayland protocol files of its build and D-Bus introspection
;; data. bash/greetd-0.10.3-advisories.patch moves bytes to 1.11.1,
;; serde_json to 1.0.157 and rpassword to 7.5 (agreety's prompt call
;; changes with it), and gives agreety the nix feature it uses (it built
;; only as part of the whole workspace).
;;
;; Archives as served (2026-12-19): Codeberg's for foot (release) and for
;; the tags of fcft, tllist and fuzzel; sourcehut's for the tags of
;; greetd and scdoc; GitHub releases for Linux-PAM and libxcrypt; GitHub's
;; archives of niri's tag and Smithay's commit.
(import "text.scm")
(import "niri-crates.scm")
(import "greetd-crates.scm")

(include-text niri-smithay-path-patch "bash/niri-26.04-smithay-path.patch")
(include-text niri-advisories-patch "bash/niri-26.04-advisories.patch")
(include-text niri-software-rendering-patch "bash/niri-26.04-software-rendering.patch")
(include-text greetd-advisories-patch "bash/greetd-0.10.3-advisories.patch")

(define scdoc-package "scdoc-1.11.4")
(define tllist-package "tllist-1.1.0")
(define fcft-package "fcft-3.3.3")
(define foot-package "foot-1.29.0")
(define fuzzel-package "fuzzel-1.15.1")
(define libxcrypt-package "libxcrypt-4.5.2")
(define linux-pam-package "linux-pam-1.7.4")
(define greetd-package "greetd-0.10.3")
(define niri-package "niri-26.04")
(define smithay-archive "smithay-ff5fa7df392cecfba049ffed55cdaa4e98a8e7ef.tar.gz")

(define %session-requires
  (append %text-requires
          (list (list fcft-package pixman-package fontconfig-package freetype-package
                      harfbuzz-package tllist-package)
                (list linux-pam-package libxcrypt-package))))
(define (session-inputs . names) (pkg-config-inputs %session-requires names))

;; The desktop's system profile: the core profile's programs, niri, foot,
;; fuzzel and the fonts (share/).
(define desktop-profile-name "desktop-profile")
(define desktop-profile
  (system-profile desktop-profile-name
                  (append core-profile-links
                          (list (list "bin/niri" "niri" "bin/niri")
                                (list "bin/foot" "foot" "bin/foot")
                                (list "bin/footclient" "foot" "bin/footclient")
                                (list "bin/fuzzel" "fuzzel" "bin/fuzzel")
                                (list "share" "fonts" "share")))
                  (list (list "niri" niri-package) (list "foot" foot-package)
                        (list "fuzzel" fuzzel-package) (list "fonts" dejavu-fonts-package))))

(define session
  (declarations
   text
   desktop-profile
   (security-identity foot-package "cpe:2.3:a:dnkl:foot:1.29.0")
   (security-identity linux-pam-package "cpe:2.3:a:linux-pam:linux-pam:1.7.4")
   (security-identity libxcrypt-package "cpe:2.3:a:besser82:libxcrypt:4.5.2")
   (security-identity greetd-package "cpe:2.3:a:kennylevinsen:greetd:0.10.3")
   (security-identity niri-package "cpe:2.3:a:yalter:niri:26.04")
   ;; A build tool: static, as its Makefile links it.
   (gnu-package scdoc-package "scdoc-1.11.4.tar.gz"
                "e1a9c2000f855123a1a50c8f897073e0ee95fc41787431efe3864c2f1c2e7092"
                (list "https://git.sr.ht/~sircmpwn/scdoc/archive/1.11.4.tar.gz")
                (static-musl)
                (configure-command ":")
                (make-flags "PREFIX=@output:out"))
   (meson-package tllist-package "tllist-1.1.0.tar.gz"
                  "0e7b7094a02550dd80b7243bcffc3671550b0f1d8ba625e4dff52517827d5d23"
                  (list "https://codeberg.org/dnkl/tllist/archive/1.1.0.tar.gz")
                  (source-directory "tllist"))
   (meson-package fcft-package "fcft-3.3.3.tar.gz"
                  "b0c0f4a599f43723736c8565b8b84337c4195077f07f1bb8bb3252bb13a2306a"
                  (list "https://codeberg.org/dnkl/fcft/archive/3.3.3.tar.gz")
                  (source-directory "fcft")
                  (apply build-inputs (session-inputs pixman-package fontconfig-package freetype-package
                                                      harfbuzz-package tllist-package))
                  (configure-flags "-Ddocs=disabled" "-Dgrapheme-shaping=enabled"
                                   "-Drun-shaping=disabled" "-Dsvg-backend=nanosvg"))
   ;; No terminfo entry (ruix has no terminfo database yet): foot says it
   ;; is an xterm-256color.
   (meson-package foot-package "foot-1.29.0.tar.gz"
                  "492c4017de59ccd6a49601e4b706274d24359a8e7b9afe3d70a0ec089f9b2fa0"
                  (list "https://codeberg.org/dnkl/foot/releases/download/1.29.0/foot-1.29.0.tar.gz")
                  (apply build-inputs (session-inputs pixman-package wayland-package
                                                      wayland-protocols-package libxkbcommon-package
                                                      fontconfig-package fcft-package))
                  (configure-flags "-Ddocs=disabled" "-Dthemes=true" "-Dgrapheme-clustering=disabled"
                                   "-Dterminfo=disabled" "-Ddefault-terminfo=xterm-256color"
                                   "-Dutmp-backend=none"))
   (meson-package fuzzel-package "fuzzel-1.15.1.tar.gz"
                  "c3ac956fc8dc1056d3db3a670efa2bbd9cb6be229f43fa3ca64d52f7445072af"
                  (list "https://codeberg.org/dnkl/fuzzel/archive/1.15.1.tar.gz")
                  (source-directory "fuzzel")
                  (apply build-inputs (append (session-inputs pixman-package wayland-package
                                                              wayland-protocols-package libxkbcommon-package
                                                              fontconfig-package fcft-package)
                                              (list scdoc-package)))
                  (configure-flags "-Denable-cairo=disabled" "-Dpng-backend=none" "-Dsvg-backend=nanosvg"))
   (gnu-package libxcrypt-package "libxcrypt-4.5.2.tar.xz"
                "71513a31c01a428bccd5367a32fd95f115d6dac50fb5b60c779d5c7942aec071"
                (list "https://github.com/besser82/libxcrypt/releases/download/v4.5.2/libxcrypt-4.5.2.tar.xz")
                (configure-flags "--disable-static" "--enable-obsolete-api=no" "--disable-werror"))
   (meson-package linux-pam-package "Linux-PAM-1.7.4.tar.xz"
                  "c343f85891c6fbdd039599612a63144a4c6ebc1b74cad7cfd1e49315d67c0ab2"
                  (list "https://github.com/linux-pam/linux-pam/releases/download/v1.7.4/Linux-PAM-1.7.4.tar.xz")
                  (source-directory "Linux-PAM-1.7.4")
                  (apply build-inputs (session-inputs libxcrypt-package))
                  (configure-flags "-Ddocs=disabled" "-Daudit=disabled" "-Deconf=disabled"
                                   "-Dlogind=disabled" "-Delogind=disabled" "-Dselinux=disabled"
                                   "-Dnis=disabled" "-Dexamples=false" "-Dxtests=false"
                                   "-Di18n=disabled" "-Dpam_userdb=disabled" "-Dpam_lastlog=disabled")
                  (without-tests "its tests read service configurations from /etc/pam.d, which builds do not have"))
   (cargo-package greetd-package "greetd-0.10.3.tar.gz"
                  "ee5cb70e0add4ca9c9fe57e47581ab0002d44c07743fb5492469f3b570db640b"
                  (list "https://git.sr.ht/~kennylevinsen/greetd/archive/0.10.3.tar.gz")
                  greetd-crates
                  (link-against-glibc)
                  (patches greetd-advisories-patch)
                  ;; Not the doc tests: R4's Rust has no rustdoc.
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (build-inputs linux-pam-package libxcrypt-package)
                  (cargo-install-paths "greetd" "agreety"))
   (cargo-package niri-package "niri-26.04.tar.gz"
                  "134c602d8e0d53413a52d6cd58f9ce7e79a07d03288ee0a51ba1abd5db1b1ad9"
                  (list "https://github.com/niri-wm/niri/archive/refs/tags/v26.04.tar.gz")
                  niri-crates
                  (link-against-glibc)
                  (extra-archives
                   (list smithay-archive
                         "2df0f01fd83ee01dc2fcd5976ac0004334b03ef567f467b6c511f11fc1c8a7b9"
                         (list "https://github.com/Smithay/smithay/archive/ff5fa7df392cecfba049ffed55cdaa4e98a8e7ef.tar.gz")))
                  (patches niri-smithay-path-patch niri-advisories-patch niri-software-rendering-patch)
                  ;; libwayland-server is loaded with dlopen (winit's wayland-dlopen
                  ;; turns it on for every libwayland): linked, so that niri's
                  ;; RUNPATH keeps its directory.
                  (build-environment
                   (environment "CARGO_GLIBC_RUSTFLAGS"
                                "-C link-arg=-Wl,--no-as-needed -C link-arg=-lwayland-server -C link-arg=-Wl,--as-needed"))
                  (apply build-inputs (session-inputs libudev-zero-package libinput-package seatd-package
                                                      mesa-package libxkbcommon-package libdisplay-info-package
                                                      pixman-package pango-package wayland-package))
                  (cargo-flags "--no-default-features" "--features" "dbus")
                  ;; Not the doc tests: R4's Rust has no rustdoc.
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (prepare-commands
                   (string-append "gzip -dc \"${DISTFILES}/" smithay-archive "\" | tar --no-same-owner -C .. -xf -
mv ../smithay-ff5fa7df392cecfba049ffed55cdaa4e98a8e7ef ../smithay-git"))
                  (post-install-commands
                   "mkdir -p \"${PREFIX}/share/niri\"
cp resources/default-config.kdl \"${PREFIX}/share/niri/config.kdl\""))))

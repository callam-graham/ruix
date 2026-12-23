;; The graphics stack of the desktop (Phase 27): Wayland, the kernel's
;; display and input interfaces, and Mesa. Against glibc, found by
;; pkg-config (pkgconf.scm). Chain entry: scheme/chains/desktop.scm.
;;
;; - wayland and wayland-protocols; libdrm (amdgpu and radeon, for Mesa's
;;   radeonsi); libevdev, mtdev, libudev-zero (libudev without systemd's
;;   udev: it reads the kernel's uevents itself) and libinput; seatd and
;;   libseat (seats without logind); hwdata and libdisplay-info (EDID;
;;   0.3, as niri's libdisplay-info-sys 0.3 requires below 0.4);
;;   pixman; xkeyboard-config and libxkbcommon (with libX11's Compose
;;   tables).
;; - Mesa 26.3 with LLVM 23 (llvm.scm): radeonsi (AMD; ACO compiles its
;;   shaders), iris (Intel; its kernels precompiled by Mesa's OpenCL C
;;   compiler, with Clang, the SPIR-V translator and SPIRV-Tools), virgl
;;   (QEMU's virtio-gpu with 3D), and llvmpipe and softpipe (software
;;   renderers, also for virtio-gpu without 3D), with EGL, GBM and GLES for
;;   Wayland, and GLX and EGL for X programs under Xwayland (x11.scm's
;;   libraries). Mako, MarkupSafe and PyYAML run Mesa's code generators;
;;   libelf (elfutils) is radeonsi's.
;;
;; Packages naming others in their .pc files list them as build inputs
;; too: `graphics-inputs` gives a list of packages with what their .pc
;; files need, and pkgconf.
;;
;; Archives as their projects' release pages served them (2026-12-19):
;; freedesktop.org's GitLab releases and download sites for Wayland,
;; libdrm, libevdev, libinput, libdisplay-info, pixman and Mesa
;; (archive.mesa3d.org); GitHub's archives of the tags for libudev-zero,
;; hwdata and libxkbcommon; GitLab's archive of xkeyboard-config's tag;
;; sourcehut's of seatd's; bitmath.org for mtdev; sourceware.org for
;; elfutils; PyPI's sdists (hashes as PyPI publishes them).
(import "build-system.scm")
(import "python-build-system.scm")
(import "python-bootstrap.scm")
(import "libraries.scm")
(import "network-services.scm")
(import "pkgconf.scm")
(import "x11.scm")
(import "llvm.scm")

(include-text libudev-zero-sound-cards-patch "bash/libudev-zero-1.0.5-sound-cards.patch")

(define wayland-package "wayland-1.26.0")
(define wayland-protocols-package "wayland-protocols-1.50")
(define libdrm-package "libdrm-2.4.134")
(define libevdev-package "libevdev-1.14.0")
(define mtdev-package "mtdev-1.1.7")
(define libudev-zero-package "libudev-zero-1.0.5")
(define libinput-package "libinput-1.33.1")
(define seatd-package "seatd-0.9.3")
(define hwdata-package "hwdata-0.414")
(define libdisplay-info-package "libdisplay-info-0.3.0")
(define pixman-package "pixman-0.46.4")
(define xkeyboard-config-package "xkeyboard-config-2.49")
(define libxkbcommon-package "libxkbcommon-1.13.3")
(define elfutils-gnu-package "elfutils-0.197-gnu")
(define mesa-package "mesa-26.3.2")
(define python-markupsafe-name "python-markupsafe-3.0.4")
(define python-mako-name "python-mako-1.4.3")
(define python-pyyaml-name "python-pyyaml-6.0.5")

;; What each package's .pc files require (Requires and Requires.private).
(define %graphics-requires
  (append
   %x11-requires
   (list (list wayland-package "libffi-3.8.3" expat-package)
        (list libinput-package libudev-zero-package libevdev-package mtdev-package)
        (list libdisplay-info-package hwdata-package)
        (list elfutils-gnu-package "zlib-1.4-gnu")
        (list mesa-package libdrm-package wayland-package libx11-package libxcb-package
              libxext-package libxfixes-package libxxf86vm-package libxshmfence-package
              xorgproto-package elfutils-gnu-package
              ;; libgallium links libLLVM and SPIRV-Tools.
              llvm-package spirv-tools-package spirv-llvm-translator-package))))

(define (graphics-inputs . names) (pkg-config-inputs %graphics-requires names))

(define graphics
  (declarations
   pkgconf
   x11
   llvm
   libraries
   network-services
   python-bootstrap
   (security-identity wayland-package "cpe:2.3:a:wayland:wayland:1.26.0")
   (security-identity libdrm-package "cpe:2.3:a:freedesktop:libdrm:2.4.134")
   (security-identity libinput-package "cpe:2.3:a:freedesktop:libinput:1.33.1")
   (security-identity libxkbcommon-package "cpe:2.3:a:xkbcommon:libxkbcommon:1.13.3")
   (security-identity pixman-package "cpe:2.3:a:pixman:pixman:0.46.4")
   (security-identity elfutils-gnu-package "cpe:2.3:a:elfutils_project:elfutils:0.197")
   (security-identity mesa-package "cpe:2.3:a:mesa3d:mesa:26.3.2")
   (meson-package wayland-package "wayland-1.26.0.tar.xz"
                  "64176eaa46e4969903e286f8e5ef8331affc17fdf03ac9b58381d2b23162b7a3"
                  (list "https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.26.0/downloads/wayland-1.26.0.tar.xz")
                  (build-inputs pkgconf-package-name "libffi-3.8.3" expat-package)
                  (configure-flags "-Ddocumentation=false" "-Ddtd_validation=false"))
   (meson-package wayland-protocols-package "wayland-protocols-1.50.tar.xz"
                  "4460c20cfcf68b994a5ee206ed15fc19ad312f16c96075186e83b0e3f4aa48a5"
                  (list "https://gitlab.freedesktop.org/wayland/wayland-protocols/-/releases/1.50/downloads/wayland-protocols-1.50.tar.xz")
                  (apply build-inputs (graphics-inputs wayland-package)))
   (meson-package libdrm-package "libdrm-2.4.134.tar.xz"
                  "ac5e74d157830eb8bee44c6a6bf3ad49774ef0dd2a72bdad74a8f20308b52a95"
                  (list "https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz")
                  (build-inputs pkgconf-package-name)
                  (configure-flags "-Damdgpu=enabled" "-Dradeon=enabled" "-Dintel=disabled"
                                   "-Dnouveau=disabled" "-Dvmwgfx=disabled" "-Domap=disabled"
                                   "-Dexynos=disabled" "-Dfreedreno=disabled" "-Dtegra=disabled"
                                   "-Dvc4=disabled" "-Detnaviv=disabled" "-Dcairo-tests=disabled"
                                   "-Dman-pages=disabled" "-Dvalgrind=disabled" "-Dudev=false"))
   (meson-package libevdev-package "libevdev-1.14.0.tar.xz"
                  "5a0966c7110648665983848bad696c7acba614a2160d2865d535397101007332"
                  (list "https://www.freedesktop.org/software/libevdev/libevdev-1.14.0.tar.xz")
                  (build-inputs pkgconf-package-name)
                  (configure-flags "-Dtests=disabled" "-Ddocumentation=disabled")
                  (without-tests "its suite needs the Check library and uinput devices"))
   (gnu-package mtdev-package "mtdev-1.1.7.tar.bz2"
                "a107adad2101fecac54ac7f9f0e0a0dd155d954193da55c2340c97f2ff1d814e"
                (list "https://bitmath.org/code/mtdev/mtdev-1.1.7.tar.bz2")
                (configure-flags "--disable-static"))
   ;; A Makefile only. bash/libudev-zero-1.0.5-sound-cards.patch lists
   ;; sound cards (/sys/class/sound/card*), which have no device number and
   ;; so are not under /sys/dev, where it finds devices: PipeWire's ALSA
   ;; monitor looks for cards.
   (gnu-package libudev-zero-package "libudev-zero-1.0.5.tar.gz"
                "bf4372f79ddbe6b0e266a3d2994ffac7018a7edf4f87632aecb5176565d96138"
                (list "https://github.com/illiliti/libudev-zero/archive/refs/tags/1.0.5.tar.gz")
                (patches libudev-zero-sound-cards-patch)
                (configure-command ":")
                (make-flags "PREFIX=@output:out" "CC=x86_64-unknown-linux-gnu-gcc")
                (without-tests "it has none"))
   (meson-package libinput-package "libinput-1.33.1.tar.gz"
                  "53639c9cfb7b7d8f61fa9e8e15b741eae8d224e3b819d7aa9ebfd6efda1fec98"
                  (list "https://gitlab.freedesktop.org/libinput/libinput/-/archive/1.33.1/libinput-1.33.1.tar.gz")
                  (apply build-inputs (graphics-inputs libudev-zero-package libevdev-package mtdev-package))
                  (configure-flags "-Dlibwacom=false" "-Ddebug-gui=false" "-Dtests=false"
                                   "-Ddocumentation=false" "-Dlua-plugins=disabled"
                                   "-Dudev-dir=@output:out/lib/udev")
                  ;; Its measuring and recording scripts need Python and evdev.
                  (post-install-commands
                   "for f in \"${PREFIX}\"/libexec/libinput/*; do if head -n 1 \"$f\" | grep -aq '^#!.*python'; then rm \"$f\"; fi; done")
                  (without-tests "its suite needs the Check library and uinput devices"))
   (meson-package seatd-package "seatd-0.9.3.tar.gz"
                  "302564d54d8e28191fadfd734f2675ecb0c9e0615a58011b89ef15dfa4dbaa96"
                  (list "https://git.sr.ht/~kennylevinsen/seatd/archive/0.9.3.tar.gz")
                  (build-inputs pkgconf-package-name)
                  (configure-flags "-Dlibseat-logind=disabled" "-Dlibseat-seatd=enabled"
                                   "-Dlibseat-builtin=enabled" "-Dserver=enabled"
                                   "-Dexamples=disabled" "-Dman-pages=disabled"))
   ;; Its own configure script; data only.
   (gnu-package hwdata-package "hwdata-0.414.tar.gz"
                "553944a95d4ffedab13745a16a9fa552394f05b273b4a8318b11b0d456b23159"
                (list "https://github.com/vcrhonek/hwdata/archive/refs/tags/v0.414.tar.gz")
                (configure-flags "--disable-blacklist")
                (without-tests "its checks validate the ID lists with Python scripts against the network's copies"))
   (meson-package libdisplay-info-package "libdisplay-info-0.3.0.tar.xz"
                  "6ae77cd937f9cf7d1321d35c116062c4911e8447010a6a713ac4286f7a9d5987"
                  (list "https://gitlab.freedesktop.org/emersion/libdisplay-info/-/releases/0.3.0/downloads/libdisplay-info-0.3.0.tar.xz")
                  (apply build-inputs (graphics-inputs hwdata-package)))
   (meson-package pixman-package "pixman-0.46.4.tar.gz"
                  "d09c44ebc3bd5bee7021c79f922fe8fb2fb57f7320f55e97ff9914d2346a591c"
                  (list "https://www.cairographics.org/releases/pixman-0.46.4.tar.gz")
                  (build-inputs pkgconf-package-name)
                  (configure-flags "-Dgtk=disabled" "-Dlibpng=disabled" "-Dopenmp=disabled"))
   (meson-package xkeyboard-config-package "xkeyboard-config-2.49.tar.gz"
                  "deda99f75a41532db85661cac01793c9b48b5e68a78ecd259fe8b3a7d8fddd61"
                  (list "https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config/-/archive/xkeyboard-config-2.49/xkeyboard-config-xkeyboard-config-2.49.tar.gz")
                  (source-directory "xkeyboard-config-xkeyboard-config-2.49")
                  (configure-flags "-Dnls=false"))
   (meson-package libxkbcommon-package "libxkbcommon-1.13.3.tar.gz"
                  "b50339154ec5351fe985cfa874cd3367e1e656b2688a1f23f3ed856fbb94d6f2"
                  (list "https://github.com/xkbcommon/libxkbcommon/archive/refs/tags/xkbcommon-1.13.3.tar.gz")
                  (source-directory "libxkbcommon-xkbcommon-1.13.3")
                  (build-inputs pkgconf-package-name xkeyboard-config-package libx11-package)
                  (configure-flags "-Denable-x11=false" "-Denable-wayland=false" "-Denable-docs=false"
                                   ;; Compose tables: libX11's locale data.
                                   (string-append "-Dx-locale-root=@input:" libx11-package
                                                  "/share/X11/locale")
                                   "-Denable-bash-completion=false" "-Denable-xkbregistry=false"
                                   (string-append "-Dxkb-config-root=@input:" xkeyboard-config-package
                                                  "/share/xkeyboard-config-2"))
                  ;; Its tool tests read HOME.
                  (prepare-commands "export HOME=\"${PWD}/ruix-home\"; mkdir -p \"${HOME}\""))
   (gnu-package elfutils-gnu-package "elfutils-0.197.tar.bz2"
                "1fdf525f22dcf796d99a99ba3ea00a1f7b1ae5421bc62e8443a708920b99b904"
                (list "https://sourceware.org/elfutils/ftp/0.197/elfutils-0.197.tar.bz2")
                (source-directory "elfutils-0.197")
                (build-inputs pkgconf-package-name "zlib-1.4-gnu")
                (configure-flags "--disable-debuginfod" "--disable-libdebuginfod")
                ;; Mesa needs only libelf. 256 of its 266 tests passed; the
                ;; others read DWARF from elfutils' own programs, which ruix
                ;; builds without debugging information.
                (without-tests "ten of its tests read debugging information from its own programs, which are built without it (the other 256 passed)"))
   (python-package python-markupsafe-name "markupsafe-3.0.4.tar.gz"
                   "2e9ad7dd851bf45fab9f75cbff4cb493fee9979e8d8c7c9c3ee119022518edd6"
                   (list "https://files.pythonhosted.org/packages/38/9b/e422a865e1d5d57d0e509b4e0bf1c1a70a7f6382c29a5aa428df994c8bc8/markupsafe-3.0.4.tar.gz")
                   (source-directory "markupsafe-3.0.4")
                   (python-build-inputs python-setuptools-name)
                   (without-tests "a build dependency of Mesa; its tests run Mesa's generators"))
   (python-package python-mako-name "mako-1.4.3.tar.gz"
                   "cd6537fe88d5fec315c55c2f8529bc4ce7a9a352ad7db3eeaa6a66e2dd4ec37a"
                   (list "https://files.pythonhosted.org/packages/5a/09/e07c4b5579a79f4b16f8d4f29f6c54514ac787c4ad506b8c4f28a0e6b0bf/mako-1.4.3.tar.gz")
                   (source-directory "mako-1.4.3")
                   (python-inputs python-markupsafe-name)
                   (python-build-inputs python-setuptools-name)
                   (without-tests "a build dependency of Mesa; its tests run Mesa's generators"))
   (python-package python-pyyaml-name "pyyaml-6.0.5.tar.gz"
                   "0a4ff1cc504d5eb9d6b29df2b701379809d9a98a6d30c09a0ae135feb9b3b5f4"
                   (list "https://files.pythonhosted.org/packages/e8/84/61687654a726c5a28b92f74c70745ee9bf769167e0222135399fe183abbe/pyyaml-6.0.5.tar.gz")
                   (source-directory "pyyaml-6.0.5")
                   (python-build-inputs python-setuptools-name)
                   (without-tests "a build dependency of Mesa; its tests run Mesa's generators"))
   (meson-package mesa-package "mesa-26.3.2.tar.xz"
                  "a517285df253e605b5f5cb3ed600c2b2d44540e32ce46aa118d244bec89b103d"
                  (list "https://archive.mesa3d.org/mesa-26.3.2.tar.xz")
                  (apply build-inputs (append (graphics-inputs libdrm-package wayland-package
                                                         wayland-protocols-package elfutils-gnu-package
                                                         "zlib-1.4-gnu" expat-package libx11-package
                                                         libxcb-package libxext-package libxfixes-package
                                                         libxxf86vm-package
                                                         libxshmfence-package xorgproto-package)
                                        (list python-mako-name python-markupsafe-name
                                              python-pyyaml-name python-packaging-name
                                              llvm-package spirv-tools-package
                                              spirv-llvm-translator-package)))
                  (configure-flags "-Dplatforms=wayland,x11"
                                   "-Dgallium-drivers=radeonsi,iris,virgl,llvmpipe,softpipe"
                                   "-Dvulkan-drivers=" "-Dllvm=enabled" "-Dshared-llvm=enabled"
                                   "-Dgallium-rusticl=false" "-Dglx=dri"
                                   "-Dxlib-lease=disabled"
                                   "-Degl=enabled" "-Dgbm=enabled" "-Dgles1=disabled" "-Dgles2=enabled"
                                   "-Dglvnd=disabled" "-Dlibunwind=disabled" "-Dvalgrind=disabled"
                                   "-Dzstd=disabled" "-Dvideo-codecs=" "-Dbuild-tests=false"
                                   "-Dmesa-clc=auto" "-Dprecomp-compiler=auto")
                  ;; Its generators need Mako, MarkupSafe, PyYAML and
                  ;; packaging, run by Meson's Python: their pure-Python
                  ;; code (without the glibc Python's C speedups).
                  (prepare-commands
                   (string-append "export PYTHONPATH=@input:" python-mako-name
                                  "/lib/python3.13/site-packages:@input:" python-markupsafe-name
                                  "/lib/python3.13/site-packages:@input:" python-pyyaml-name
                                  "/lib/python3.13/site-packages:@input:" python-packaging-name
                                  "/lib/python3.13/site-packages\n"
                                  ;; Intel's instruction-table generator imports
                                  ;; ctypes, unused; Meson's Python has no _ctypes.
                                  "grep -qx 'import ctypes' src/intel/compiler/gen/gen_inst_info.py && "
                                  "sed -i '/^import ctypes$/d' src/intel/compiler/gen/gen_inst_info.py"))
                  (without-tests "-Dbuild-tests=false: its unit tests need GoogleTest"))))

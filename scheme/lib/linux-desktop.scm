;; The desktop kernel (Phase 25): the server kernel's configuration with
;; graphics, Wi-Fi, Bluetooth, sound, input and the like as loadable
;; modules (bash/linux-desktop.sh), installed with it under
;; lib/modules/6.12.121 (bash/linux-modules.sh). Servers keep the server
;; kernel, which has every driver they use built in and no modules.
;; Firmware for the modules: scheme/lib/linux-firmware.scm.
;;
;; kmod's depmod indexes the modules (modules.dep, modules.alias) in the
;; kernel's build; BusyBox's modprobe reads them on the machine. kmod's
;; signature was checked on 2026-12-18: Lucas De Marchi's key
;; (EAB33C9690013C733916AC839BA2A5A630CBEA53).
(import "build-system.scm")
(import "linux-server.scm")

(include-text linux-desktop-sh "bash/linux-desktop.sh")
(include-text linux-modules-sh "bash/linux-modules.sh")

;; A kernel step that also installs modules: kmod's depmod indexes them.
(define (%linux-desktop-step name script config)
  (system-step name script (list "linux-6.12.121.tar.xz") "" ""
               (list)
               (append (list config system-musl "elfutils-0.191" "openssl-3.5.10" "zlib-1.4"
                             "kmod-34.4")
                       linux-tools)
               (list (environment "LINUX_STAGE" "kernel")
                     (environment "MUSL" (string-append "@input:" system-musl))
                     (environment "ELF" "@input:elfutils-0.191")
                     (environment "OPENSSL" "@input:openssl-3.5.10")
                     (environment "ZLIB" "@input:zlib-1.4")
                     (environment "KMOD" "@input:kmod-34.4")
                     (environment "LINUX_CONFIG" (string-append "@input:" config)))
               (list)))

(define kmod
  (meson-package "kmod-34.4" "kmod-34.4.tar.xz"
                 "4c7942dda4793d08f975270322db582c9701438afd4d76ed9e6e7cf4094cb967"
                 (list "https://cdn.kernel.org/pub/linux/utils/kernel/kmod/kmod-34.4.tar.xz")
                 ;; No compressed modules, no signatures, no documentation
                 ;; (scdoc) or shell completions.
                 (configure-flags "-Dzstd=disabled" "-Dxz=disabled" "-Dzlib=disabled"
                                  "-Dopenssl=disabled" "-Dmanpages=false" "-Ddocs=false"
                                  "-Dbashcompletiondir=no" "-Dfishcompletiondir=no"
                                  "-Dzshcompletiondir=no")))

(define linux-desktop
  (declarations
   linux-server
   kmod
   (security-identity "kmod-34.4" "cpe:2.3:a:kmod_project:kmod:34.4")
   (security-identity "linux-6.12.121-desktop" "cpe:2.3:o:linux:linux_kernel:6.12.121")
   (%linux-server-step "linux-config-6.12.121-desktop"
                       (string-append linux-6.12.121-sh linux-desktop-sh)
                       "linux-config-6.12.121-server")
   (%linux-desktop-step "linux-6.12.121-desktop"
                        (string-append linux-6.12.121-sh linux-modules-sh)
                        "linux-config-6.12.121-desktop")))

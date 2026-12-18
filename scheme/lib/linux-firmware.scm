;; Firmware for the kernel's drivers (Phase 25): subsets of linux-firmware,
;; the blobs device makers publish for Linux (blobs are allowed in ruix).
;; Each subset is installed by linux-firmware's own copy-firmware.sh, one
;; path prefix at a time (files and the links WHENCE lists), with the
;; licences; the kernel loads from <package>/lib/firmware
;; (kernel-modules-service-type or kernel-firmware-service-type,
;; scheme/lib/services/hardware.scm).
;;
;; - linux-firmware-desktop: graphics (AMD, Intel i915 and xe), Wi-Fi and
;;   Bluetooth (Intel, MediaTek, Realtek), Realtek Ethernet;
;; - linux-firmware-net: Ethernet adapters of servers (Realtek, Intel
;;   E800 series, Broadcom NetXtreme II).
;;
;; The signature was checked on 2026-12-18: Josh Boyer's key
;; (4CDE8575E547BF835FE15807A31B6BD72486CFD6), linux-firmware's maintainer,
;; over the uncompressed tar (kernel.org's .tar.sign).
(import "build-system.scm")

(define linux-firmware-version "20261124")

(define (%firmware-subset name prefixes)
  (gnu-package (string-append name "-" linux-firmware-version)
               (string-append "linux-firmware-" linux-firmware-version ".tar.xz")
               "2cabe10253005f55bf4bbc0ebb25c0964d66f7c4121ffa47853ff1e70ea1aa54"
               (list (string-append "https://cdn.kernel.org/pub/linux/kernel/firmware/linux-firmware-"
                                    linux-firmware-version ".tar.xz"))
               (source-directory (string-append "linux-firmware-" linux-firmware-version))
               ;; Nothing to build: install the subset here, and leave make
               ;; install nothing to do.
               (configure-command
                (string-append
                 "for p in " (string-join prefixes " ") "; do "
                 "sh ./copy-firmware.sh -p \"$p\" \"${PREFIX}/lib/firmware\" || exit 1; done; "
                 "mkdir -p \"${PREFIX}/share/licenses/linux-firmware\"; "
                 "cp -r LICENSES WHENCE \"${PREFIX}/share/licenses/linux-firmware/\"; "
                 "printf 'all:\\ninstall:\\n' > Makefile"))
               (without-tests "firmware is data; its checks (pre-commit) lint the repository")))

(define linux-firmware
  (declarations
   (%firmware-subset "linux-firmware-desktop"
                     (list "amdgpu/" "i915/" "xe/" "intel/iwlwifi/" "intel/ibt-" "mediatek/"
                           "rtl_bt/" "rtw88/" "rtw89/" "rtl_nic/"))
   (%firmware-subset "linux-firmware-net"
                     (list "rtl_nic/" "intel/ice/" "bnx2x/"))))

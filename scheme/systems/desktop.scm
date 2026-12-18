;; A desktop's hardware (Phase 25): the desktop kernel, whose drivers for
;; graphics, Wi-Fi, Bluetooth and sound are modules, loaded for the devices
;; present (and those plugged in later), with their firmware; the image
;; boots on UEFI (GRUB) as well as BIOS machines. A graphical session is
;; not part of ruix yet.
(import "../lib/linux-desktop.scm")
(import "../lib/linux-firmware.scm")
(import "../lib/grub.scm")
(import "../lib/image-tools.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/hardware.scm")

(operating-system
  (host-name "desktop")
  (timezone "UTC")
  (kernel "linux-6.12.121-desktop")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile" "grub-efi-2.14"))
  (packages (list "core-profile"))
  (definitions linux-desktop linux-firmware grub image-tools)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service kernel-modules-service-type
                  (kernel-modules-configuration "linux-6.12.121-desktop"
                    (kernel-firmware "linux-firmware-desktop-20261124")))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "core-profile" "setgroups-shim"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example"))))))

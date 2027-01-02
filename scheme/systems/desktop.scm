;; A desktop's hardware (Phase 25): the desktop kernel, whose drivers for
;; graphics, Wi-Fi, Bluetooth and sound are modules, loaded for the devices
;; present (and those plugged in later), with their firmware; the image
;; boots on UEFI (GRUB) as well as BIOS machines. The graphical session
;; (Phase 27): greetd asks for a name and password on the first virtual
;; terminal and starts niri, with seatd handing it the devices; foot is
;; the terminal (Mod+T in niri's default configuration opens Alacritty:
;; change it to foot in ~/.config/niri/config.kdl) and fuzzel the
;; launcher. X programs run through xwayland-satellite and Xwayland;
;; PipeWire plays sound (alice is in the audio group, which has the sound
;; cards), and D-Bus runs the system bus and a bus per session. Replace the
;; password hash (`openssl passwd -6`), or set one with `passwd` over SSH;
;; alice can change their own with `passwd` (privileged-program-service-type).
(import "../lib/linux-desktop.scm")
(import "../lib/linux-firmware.scm")
(import "../lib/grub.scm")
(import "../lib/image-tools.scm")
(import "../lib/microcode.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/hardware.scm")
(import "../lib/services/desktop.scm")
(import "../lib/session.scm")
(import "../lib/accounts.scm")
(import "../lib/userland.scm")
(import "../lib/services/accounts.scm")

(operating-system
  (host-name "desktop")
  (timezone "UTC")
  (kernel "linux-6.12.121-desktop")
  (microcode (list "amd-microcode-20261124" "intel-microcode-20261110"))
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile" "grub-efi-2.14"))
  (packages (list "desktop-profile"))
  (definitions linux-desktop linux-firmware grub image-tools session accounts userland cpu-microcode)
  (groups (list (user-group "users" 100) (user-group "audio" 63)))
  (users (list (user-account "alice" 1000 "users" "/home/alice"
                             (shell "/ruix/current/profile/bin/sh")
                             (supplementary-groups "seat" "audio")
                             (password "$6$replace-me$replace-me"))))
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service kernel-modules-service-type
                  (kernel-modules-configuration "linux-6.12.121-desktop"
                    (kernel-firmware "linux-firmware-desktop-20261124")
                    (device-group "snd" "audio")))
         (service seatd-service-type)
         (service dbus-service-type)
         (service greetd-service-type
                  (greetd-configuration (greetd-users "alice") (session-pipewire)))
         (service account-programs-service-type)
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "desktop-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example"))))))

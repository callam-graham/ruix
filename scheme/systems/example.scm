;; A minimal ruix machine: the R2.12 system (core-profile, Linux,
;; BusyBox) with the R6 image tools, DHCP, NTP, system logging and an SSH
;; server.
;;
;;   ruix system build scheme/systems/example.scm --store DIR
;;   ruix image <generation> --store DIR --init <steelman> --ruix <ruix> --output disk.img
;;
;; Replace the SSH key with your own (ssh-mldsa44-ed25519 keys need
;; OpenSSH 10.6 or later on the client).
(import "../lib/linux-x86_64.scm")
(import "../lib/image-tools.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")

(operating-system
  (host-name "example")
  (timezone "UTC")
  (kernel "linux-6.12.121")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-x86_64 image-tools userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example"))))))

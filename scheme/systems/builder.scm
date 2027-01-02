;; A homelab's build host (Phase 25): its daemon builds for every user of
;; the machine, substituting from ruix's GitHub releases, and it serves
;; what it has built to the homelab's other machines, signed with its own
;; key. Make the key with
;;   ruix substitute-key generate builder-1 --secret-out DIR/ruix-substitutes/secret-key
;; (which prints the public key the other machines trust) and send it with
;;   ruix deploy <generation> ... --secrets DIR
;; Another machine then declares
;;   (substitute-server "http://builder.home.arpa:8080" "<the printed key>")
;; in its ruix-daemon-configuration.
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/microcode.scm")
(import "../lib/grub.scm")
(import "../lib/network-security.scm")
(import "../lib/ruix-self.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/network.scm")
(import "../lib/services/hardware.scm")
(import "../lib/services/ruix.scm")

(operating-system
  (host-name "builder")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (microcode (list "amd-microcode-20261124" "intel-microcode-20261110"))
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile" "grub-efi-2.14"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools grub network-security ruix-self userland cpu-microcode)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (service firewall-service-type
                  (firewall-configuration (allow-tcp 22)))
         (service ruix-daemon-service-type
                  (ruix-daemon-configuration
                   (substitute-server "https://github.com/callam-graham/ruix/releases/download/substitutes-r6"
                                      "replace-with-keys/substitutes.pub")))
         (service substitute-server-service-type
                  (substitute-server-configuration (substitute-port 8080)))
         ;; Every driver it uses is built in: no module may load after boot.
         (service kernel-module-lock-service-type))))

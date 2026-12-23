;; A machine on a WireGuard network with post-quantum keys: example.scm's
;; machine on the server kernel, with the firewall, a WireGuard interface
;; and Rosenpass (scheme/lib/services/network.scm). Send its keys with
;;   ruix deploy <generation> ... --secrets DIR
;; DIR/wireguard/wg0.key (`wg genkey`), and DIR/rosenpass-wg0/secret-key
;; and public-key (`rosenpass gen-keys --secret-key ... --public-key ...`).
;; Replace the peer's WireGuard public key, and give its Rosenpass public
;; key as base64 text, here read from a file next to this one:
;;   (include-text peer-rosenpass-key "peer.rosenpass.b64")
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/network-security.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/network.scm")

(define peer-rosenpass-key "replace-with-the-peer's-rosenpass-public-key-in-base64")

(operating-system
  (host-name "vpn")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools network-security userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         ;; SSH from anywhere; node metrics only through the tunnel.
         (service firewall-service-type
                  (firewall-configuration
                   (allow-tcp 22)
                   (on-interface "wg0" (allow-tcp 9100))))
         (service wireguard-service-type
                  (wireguard-interface "wg0" (list "10.77.0.1/24") 51820
                    (list (wireguard-peer "peer" "REPLACEwithTHEpeersWIREGUARDpublicKEYaaaaaa="
                                          (list "10.77.0.2/32")
                                          (peer-endpoint "peer.example.org:51820")
                                          (persistent-keepalive 25)
                                          (rosenpass-peer peer-rosenpass-key "peer.example.org:9999")))
                    (rosenpass-port 9999))))))

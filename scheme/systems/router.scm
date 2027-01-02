;; A home router (Phase 25), behind the ISP's router: "wan" takes an
;; address from the ISP's router by DHCP (which forwards WireGuard's port
;; here), "lan" serves the machines behind it, and VLAN 20 on it keeps
;; other devices (IoT) apart. Remote devices join over WireGuard with a
;; static post-quantum preshared key each (phones cannot run Rosenpass).
;; The router hands out addresses on lan and iot and answers their DNS
;; queries (dnsmasq), resolving names itself with DNSSEC (Unbound). Its
;; public address may change: dynamic DNS keeps vpn.example.dedyn.io at it
;; (deSEC; the token is DIR/dynamic-dns/token), and machines at home get
;; the router's LAN address for that name instead (split-horizon DNS).
;; Replace the MAC addresses with the router's own, and make the keys with
;;   ruix wireguard keypair --secrets DIR --interface wg0
;;   ruix wireguard peer phone --secrets DIR --interface wg0 \
;;     --address 10.8.0.2/32 --endpoint vpn.example.dedyn.io:51820 --dns 10.8.0.1 --qr
;; which prints the wireguard-peer to put below; send DIR with
;;   ruix deploy <generation> ... --secrets DIR
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/microcode.scm")
(import "../lib/network-security.scm")
(import "../lib/network-services.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/network.scm")
(import "../lib/services/router.scm")

(operating-system
  (host-name "router")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (microcode (list "amd-microcode-20261124" "intel-microcode-20261110"))
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools network-security network-services userland cpu-microcode)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service networking-service-type
                  (networking-configuration
                   (network-interface "wan" (interface-mac "52:54:00:00:00:01") (interface-dhcp))
                   (network-interface "lan" (interface-mac "52:54:00:00:00:02")
                                      (interface-addresses "192.168.10.1/24"))
                   (network-vlan "iot" "lan" 20 (interface-addresses "192.168.20.1/24"))
                   (name-servers "127.0.0.1")
                   (ip-forwarding)))
         ;; Unbound resolves for the router itself and for dnsmasq, which
         ;; serves the LAN: names of its machines under home.arpa, the rest
         ;; through Unbound.
         (service unbound-service-type
                  (unbound-configuration
                   (unbound-listen "127.0.0.1" "::1" "127.0.0.1@5335")
                   (unbound-local-address "vpn.example.dedyn.io" "192.168.10.1")))
         (service dynamic-dns-service-type
                  (dynamic-dns-configuration
                   (ddns-hostname "vpn.example.dedyn.io")
                   (ddns-desec)
                   (ddns-interface "wan")))
         (service dnsmasq-service-type
                  (dnsmasq-configuration
                   (dnsmasq-interfaces "lan" "iot" "wg0")
                   (dhcp-range "192.168.10.100" "192.168.10.200" "12h")
                   (dhcp-range "192.168.20.100" "192.168.20.200" "12h")
                   (dhcp-host "52:54:00:00:00:10" "192.168.10.5" "nas")
                   (local-domain "home.arpa")
                   (dns-upstream "127.0.0.1#5335")))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (service firewall-service-type
                  (firewall-configuration
                   ;; SSH only from the LAN and the tunnel.
                   (on-interface "lan" (allow-tcp 22))
                   (on-interface "wg0" (allow-tcp 22))
                   ;; The LAN and the tunnel reach the internet and each
                   ;; other; IoT devices reach only the internet.
                   (forward (on-interface "lan" (allow-all))
                            (on-interface "wg0" (allow-all))
                            (on-interface "iot" (to-interface "wan" (allow-all))))
                   (masquerade "wan")))
         (service wireguard-service-type
                  (wireguard-interface "wg0" (list "10.8.0.1/24") 51820
                    (list (wireguard-peer "phone" "REPLACEwithTHEphonesWIREGUARDpublicKEYaaaaa="
                                          (list "10.8.0.2/32")
                                          (preshared-key))))))))

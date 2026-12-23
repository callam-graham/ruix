;; A photo library: imago (scheme/lib/services/imago.scm), with the photos
;; people upload on a disk of their own, beside a directory of older photos
;; that it only reads, behind the reverse proxy of web.scm. Send the secrets
;; with
;;   ruix deploy <generation> ... --secrets DIR
;; where DIR has acme/cloudflare-token and imago/admin.
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/ruix-web.scm")
(import "../lib/imago.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/web.scm")
(import "../lib/services/imago.scm")

(operating-system
  (host-name "photos")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools ruix-web imago userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")
                      (file-system "/srv/photos" "LABEL=PHOTOS" "ext4" (create-mount-point))))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (service imago-service-type
                  (imago-configuration
                   (list (imago-library "Ann" "/srv/photos/older"))
                   (imago-photos "/srv/photos/imago")))
         (service acme-service-type
                  (acme-configuration "admin@example.org"
                                      (list (acme-certificate "web" (list "example.org" "*.example.org")))))
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "photos.example.org" (unix-backend "/run/imago" "http.sock"))))))))

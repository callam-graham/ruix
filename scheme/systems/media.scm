;; A media server: selah (scheme/lib/services/selah.scm) on a disk of its
;; own, read-only, behind the reverse proxy of web.scm. Send the secrets with
;;   ruix deploy <generation> ... --secrets DIR
;; where DIR has acme/cloudflare-token, selah/admin and selah/tmdb.
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/ruix-web.scm")
(import "../lib/selah.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/web.scm")
(import "../lib/services/selah.scm")

(operating-system
  (host-name "media")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools ruix-web selah userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")
                      (file-system "/srv/media" "LABEL=MEDIA" "ext4"
                                   (mount-options "ro") (create-mount-point))))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (service selah-service-type
                  (selah-configuration
                   (list (selah-library "movies" "/srv/media/Movies")
                         (selah-library "shows" "/srv/media/Shows")
                         (selah-library "music" "/srv/media/Music")
                         (selah-library "audiobooks" "/srv/media/Audiobooks"))
                   (selah-tmdb-key)))
         (service acme-service-type
                  (acme-configuration "admin@example.org"
                                      (list (acme-certificate "web" (list "example.org" "*.example.org")))))
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "media.example.org" (unix-backend "/run/selah" "http.sock"))))))))

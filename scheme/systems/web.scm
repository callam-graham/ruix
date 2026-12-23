;; A web server: example.scm's machine on the server kernel, with the
;; reverse proxy in front of a service and certificates from Let's Encrypt
;; by DNS-01 through Cloudflare, each in its own container
;; (scheme/lib/services/web.scm). Send the Cloudflare token with
;;   ruix deploy <generation> ... --secrets DIR   (DIR/acme/cloudflare-token)
;; The backend here is a placeholder: a service listening on
;; /run/app/http.sock, in a container of its own, would serve app.example.org.
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/ruix-web.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/web.scm")

(operating-system
  (host-name "web")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools ruix-web userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (simple-service "app-socket" activation-service-type
                         (list (create-directory "/run/app" 493)))
         (service acme-service-type
                  (acme-configuration "admin@example.org"
                                      (list (acme-certificate "web" (list "example.org" "*.example.org")))))
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "app.example.org" (unix-backend "/run/app" "http.sock"))))))))

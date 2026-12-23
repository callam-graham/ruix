;; A database server for apps on the same machine: SurrealDB
;; (scheme/lib/services/surrealdb.scm). Send its root password with
;;   ruix deploy <generation> ... --secrets DIR
;; where DIR has surrealdb/root.
(import "../lib/linux-server.scm")
(import "../lib/image-tools.scm")
(import "../lib/surrealdb.scm")
(import "../lib/userland.scm")
(import "../lib/services/openssh.scm")
(import "../lib/services/base.scm")
(import "../lib/services/surrealdb.scm")

(operating-system
  (host-name "database")
  (timezone "UTC")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools surrealdb userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service ntp-service-type)
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration
                   "base-profile"
                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAAreplace-me example")))
         (service surrealdb-service-type
                  (surrealdb-configuration (surrealdb-memory-mib 2048))))))

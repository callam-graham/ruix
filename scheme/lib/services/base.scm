;; Core system services (Phase 16): networking (static or DHCP), NTP and
;; system logging, all from BusyBox. Each runs sandboxed with only the
;; capabilities it needs.
;;
;;   (service dhcp-client-service-type (dhcp-client "eth0"))
;;   (service static-networking-service-type
;;            (static-networking "eth0" "192.168.1.10/24" "192.168.1.1" (list "192.168.1.1")))
;;   (service ntp-service-type (ntp-configuration (list "pool.ntp.org")))
;;   (service syslog-service-type)
;;
;; The networking services are named "networking", so others can require
;; it: (requirement "networking"). DNS servers go to /run/ruix/net/resolv.conf,
;; which /etc/resolv.conf points at.

(define base-busybox "busybox-1.38.0")
(define (%busybox) (file-append base-busybox "/bin/busybox"))

;; /etc/resolv.conf links to a file the networking service may write.
(define (%resolver-activation)
  (list (create-directory "/run/ruix/net" 493)
        (activation-link "/run/ruix/net/resolv.conf" "/etc/resolv.conf")))

;; Static networking: `address` is "a.b.c.d/prefix".
(define (static-networking interface address gateway nameservers)
  (list "static-networking" interface address gateway nameservers))

(define static-networking-service-type
  (service-type
   "static-networking"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (%busybox)) (interface (list-ref c 1)))
          (list (steelman-service "networking"
                  (list bb "sh" "-c"
                        (string-append
                         bb " ip link set lo up && "
                         bb " ip link set " interface " up && "
                         bb " ip addr add " (list-ref c 2) " dev " interface " && "
                         (if (equal? (list-ref c 3) "") ""
                             (string-append bb " ip route add default via " (list-ref c 3) " && "))
                         bb " printf '" (apply string-append
                                               (map (lambda (n) (string-append "nameserver " n "\\n"))
                                                    (list-ref c 4)))
                         "' > /run/ruix/net/resolv.conf"))
                  (user "root") (capabilities "net_admin") (writable-paths "/run/ruix/net")
                  (one-shot)
                  (stop-command bb "sh" "-c"
                                (string-append bb " ip addr flush dev " interface "; "
                                               bb " ip link set " interface " down")))))))
    (service-extension activation-service-type (lambda (c) (%resolver-activation))))
   (%refuse-extensions "static-networking")
   (%refuse-extensions "static-networking")
   (list)))

;; DHCP with BusyBox's udhcpc; its script applies the lease.
(define (dhcp-client interface) (list "dhcp-client" interface))

(define (%udhcpc-script)
  (let ((bb (%busybox)))
    (string-append
     "#!" bb " sh\n"
     "# Applies udhcpc's lease (written by ruix's dhcp-client-service-type).\n"
     "B=" bb "\n"
     "case \"$1\" in\n"
     "  deconfig)\n"
     "    $B ip addr flush dev \"$interface\"\n"
     "    $B ip link set \"$interface\" up ;;\n"
     "  bound|renew)\n"
     "    $B ip addr flush dev \"$interface\"\n"
     "    $B ip addr add \"$ip/${mask:-24}\" dev \"$interface\"\n"
     "    if [ -n \"$router\" ]; then\n"
     "      while $B ip route del default 2>/dev/null; do :; done\n"
     "      for r in $router; do $B ip route add default via \"$r\" dev \"$interface\"; break; done\n"
     "    fi\n"
     "    : > /run/ruix/net/resolv.conf.new\n"
     "    for d in $dns; do echo \"nameserver $d\" >> /run/ruix/net/resolv.conf.new; done\n"
     "    $B mv /run/ruix/net/resolv.conf.new /run/ruix/net/resolv.conf ;;\n"
     "esac\n")))

(define dhcp-client-service-type
  (service-type
   "dhcp-client"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (%busybox)))
          (list (steelman-service "networking"
                  (list bb "udhcpc" "-f" "-i" (cadr c) "-s" "/etc/ruix/udhcpc.script")
                  (user "root") (capabilities "net_admin" "net_raw" "net_bind_service")
                  (writable-paths "/run/ruix/net"))))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file "/etc/ruix/udhcpc.script" (%udhcpc-script) 493))))
    (service-extension activation-service-type
      (lambda (c) (cons (activation-program "lo-up" (list (%busybox) "ip" "link" "set" "lo" "up"))
                        (%resolver-activation)))))
   (%refuse-extensions "dhcp-client")
   (%refuse-extensions "dhcp-client")
   (list)))

;; NTP with BusyBox's ntpd (the busybox-1.38.0-ntpd package): it sets the
;; clock as the ntp account (uid 123), keeping only CAP_SYS_TIME.
(define (ntp-configuration servers) (list "ntp-configuration" servers))

(define ntp-service-type
  (service-type
   "ntp"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "ntpd"
                (append (list (file-append "busybox-1.38.0-ntpd" "/bin/busybox") "ntpd" "-n")
                        (apply append (map (lambda (s) (list "-p" s)) (cadr c))))
                (user "ntp") (capabilities "sys_time") (requirement "networking")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "ntp" 123) (user-account "ntp" 123 "ntp" "/var/empty")))))
   (%refuse-extensions "ntp")
   (%refuse-extensions "ntp")
   (ntp-configuration (list "pool.ntp.org"))))

;; System logging: syslogd writes /var/log/messages, rotated at `size`
;; KiB with `keep` old files; klogd forwards the kernel's messages.
(define (syslog-configuration size keep) (list "syslog-configuration" size keep))

(define syslog-service-type
  (service-type
   "syslog"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (%busybox)))
          ;; syslogd creates /dev/log; as root without capabilities it can
          ;; write only the root-owned /dev and /var/log.
          (list (steelman-service "syslogd"
                  (list bb "syslogd" "-n" "-O" "/var/log/messages"
                        "-s" (number->string (list-ref c 1)) "-b" (number->string (list-ref c 2)))
                  (user "root") (writable-paths "/dev" "/var/log"))
                (steelman-service "klogd" (list bb "klogd" "-n")
                  (user "root") (capabilities "syslog") (requirement "syslogd"))))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory "/var/log" 493)))))
   (%refuse-extensions "syslog")
   (%refuse-extensions "syslog")
   (syslog-configuration 1024 3)))

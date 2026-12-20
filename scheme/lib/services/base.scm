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
;; Privileged programs (Phase 27): set-user-ID root copies of store
;; programs in /run/privileged/bin, remade at every activation (steelman
;; mounts /run/privileged without nosuid at boot; the store has no
;; set-user-ID files). %passwd-program lets people change their own
;; passwords (a BusyBox with only passwd):
;;
;;   (service privileged-program-service-type (list %passwd-program))
;;
;; Other services may extend it with lists of (privileged-program name file).
;; Put /run/privileged/bin first on PATH (the desktop session does).
;;
;; The networking services are named "networking", so others can require
;; it: (requirement "networking"). DNS servers go to /run/ruix/net/resolv.conf,
;; which /etc/resolv.conf points at.

(define base-busybox "busybox-1.38.0")
(define (%busybox) (file-append base-busybox "/bin/busybox"))

(define (privileged-program name file)
  (list "privileged-program" (string-field "program name" name) (string-field "program file" file)))
(define %passwd-program
  (privileged-program "passwd" (file-append "busybox-1.38.0-passwd" "/bin/passwd")))
(define %privileged-bin "/run/privileged/bin")
;; Copied under a temporary name and renamed, so the program is never
;; there without its owner and mode.
(define (%privileged-activation program)
  (let ((name (cadr program))
        (file (caddr program))
        (bb (%busybox))
        (new (string-append %privileged-bin "/." (cadr program) ".new")))
    (activation-program
     (string-append "privileged-" name)
     (list bb "sh" "-c"
           (string-append "set -e; " bb " mkdir -p " %privileged-bin "; "
                          bb " cp " file " " new "; "
                          bb " chown 0:0 " new "; "
                          bb " chmod 4755 " new "; "
                          bb " mv -f " new " " %privileged-bin "/" name)))))
(define privileged-program-service-type
  (service-type
   "privileged-programs"
   (list (service-extension activation-service-type
           (lambda (programs) (map %privileged-activation programs))))
   %concatenate
   (lambda (programs extra) (append programs extra))
   (list)))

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

;; --- Several interfaces (Phase 25): links named by MAC address, VLANs,
;; bridges, static addresses and routes, DHCP on chosen interfaces, and IP
;; forwarding, for routers and machines with more than one interface.
;;
;;   (service networking-service-type
;;            (networking-configuration
;;             (network-interface "wan" (interface-mac "52:54:00:00:00:01") (interface-dhcp))
;;             (network-interface "lan" (interface-mac "52:54:00:00:00:02")
;;                                (interface-addresses "192.168.10.1/24"))
;;             (network-vlan "iot" "lan" 20 (interface-addresses "192.168.20.1/24"))
;;             (network-bridge "br0" (list "lan1" "lan2") (interface-addresses "10.1.0.1/24"))
;;             (network-route "10.9.0.0/16" "192.168.10.254")
;;             (name-servers "127.0.0.1")
;;             (ip-forwarding)))
;;
;; The one-shot service "networking" renames interfaces that have an
;; interface-mac (give them names that are not the kernel's, such as
;; "wan", so a rename never collides with another interface), creates
;; bridges and VLANs, adds addresses, brings the links up and adds routes.
;; Each interface with (interface-dhcp) gets its own DHCP client service,
;; "dhcp-<interface>", which sets the default route from the lease; it
;; writes the lease's DNS servers to resolv.conf only when the
;; configuration has no name-servers. With (ip-forwarding) the machine
;; forwards IPv4 and IPv6 (the firewall still decides what passes), and
;; DHCP interfaces keep accepting IPv6 router advertisements.

(define (network-interface name . options)
  (list "network-interface" (string-field "interface" name)
        (%options (string-append "network-interface " name) options)))
(define (network-vlan name parent id . options)
  (list "network-vlan" (string-field "interface" name) (string-field "VLAN parent" parent) id
        (%options (string-append "network-vlan " name) options)))
(define (network-bridge name members . options)
  (list "network-bridge" (string-field "interface" name) (list-field "bridge members" members)
        (%options (string-append "network-bridge " name) options)))
(define (interface-mac mac) (%option "mac" (string-field "MAC address" mac)))
(define (interface-addresses . addresses) (%option "addresses" addresses))
(define (interface-dhcp) (%option "dhcp" 1))
(define (interface-mtu n) (%option "mtu" n))
(define (network-route destination gateway)
  (list "network-route" (string-field "route destination" destination) (string-field "gateway" gateway)))
(define (name-servers . servers) (list "name-servers" servers))
(define (ip-forwarding) (list "ip-forwarding"))
(define (%net-item i)
  (if (and (list? i) (member (car i) (list "network-interface" "network-vlan" "network-bridge"
                                           "network-route" "name-servers" "ip-forwarding")))
      i
      (error "networking-configuration: expected network-interface, network-vlan, network-bridge, network-route, name-servers or ip-forwarding")))
(define (networking-configuration . items)
  (list "networking-configuration" (map %net-item items)))

(define (%net-items c tag) (filter (lambda (i) (equal? (car i) tag)) (cadr c)))
;; Every link (interface, VLAN or bridge): its name and options.
(define (%net-links c)
  (map (lambda (i)
         (cond ((equal? (car i) "network-interface") (list (list-ref i 1) (list-ref i 2)))
               ((equal? (car i) "network-vlan") (list (list-ref i 1) (list-ref i 4)))
               (else (list (list-ref i 1) (list-ref i 3)))))
       (filter (lambda (i) (member (car i) (list "network-interface" "network-vlan" "network-bridge")))
               (cadr c))))
(define (%net-dhcp-links c)
  (map car (filter (lambda (l) (equal? (%get (cadr l) "dhcp" 0) 1)) (%net-links c))))
(define (%net-servers c)
  (let ((found (%net-items c "name-servers"))) (if (null? found) (list) (cadr (car found)))))
(define (%net-forwarding? c) (not (null? (%net-items c "ip-forwarding"))))

(define (%networking-up c)
  (let ((bb (%busybox)))
    (string-append
     "set -e; B=" bb "; "
     ;; Wait (up to 10 seconds) for a physical interface to appear.
     "wait_for() { i=0; while [ ! -e \"/sys/class/net/$1\" ]; do i=$((i+1)); "
     "[ $i -le 50 ] || { echo \"networking: no interface $1\" >&2; return 1; }; $B sleep 0.2; done; }; "
     "rename() { i=0; while :; do for d in /sys/class/net/*; do n=${d##*/}; "
     "if [ \"$($B cat $d/address)\" = \"$2\" ]; then "
     "if [ \"$n\" != \"$1\" ]; then $B ip link set dev \"$n\" down; $B ip link set dev \"$n\" name \"$1\"; fi; return 0; fi; done; "
     "i=$((i+1)); [ $i -le 50 ] || { echo \"networking: no interface has MAC $2\" >&2; return 1; }; $B sleep 0.2; done; }; "
     "$B ip link set lo up; "
     (if (%net-forwarding? c)
         "echo 1 > /proc/sys/net/ipv4/ip_forward; echo 1 > /proc/sys/net/ipv6/conf/all/forwarding; "
         "")
     (apply string-append
            (map (lambda (i)
                   (let* ((name (list-ref i 1)) (mac (%get (list-ref i 2) "mac" "")))
                     (if (equal? mac "")
                         (string-append "wait_for " name "; ")
                         (string-append "rename " name " " mac "; "))))
                 (%net-items c "network-interface")))
     (apply string-append
            (map (lambda (b)
                   (string-append
                    "$B ip link delete " (list-ref b 1) " 2>/dev/null || true; "
                    "$B ip link add name " (list-ref b 1) " type bridge; "
                    (apply string-append
                           (map (lambda (m) (string-append "wait_for " m "; $B ip link set dev " m " master "
                                                           (list-ref b 1) "; $B ip link set dev " m " up; "))
                                (list-ref b 2)))))
                 (%net-items c "network-bridge")))
     (apply string-append
            (map (lambda (v)
                   (string-append
                    "$B ip link delete " (list-ref v 1) " 2>/dev/null || true; "
                    "$B ip link add link " (list-ref v 2) " name " (list-ref v 1)
                    " type vlan id " (number->string (list-ref v 3)) "; "))
                 (%net-items c "network-vlan")))
     (apply string-append
            (map (lambda (l)
                   (let ((name (car l)) (o (cadr l)))
                     (string-append
                      (let ((m (%get o "mtu" 0)))
                        (if (equal? m 0) "" (string-append "$B ip link set dev " name " mtu " (number->string m) "; ")))
                      "$B ip address flush dev " name "; "
                      (apply string-append
                             (map (lambda (a) (string-append "$B ip address add " a " dev " name "; "))
                                  (%get o "addresses" (list))))
                      (if (and (%net-forwarding? c) (equal? (%get o "dhcp" 0) 1))
                          (string-append "echo 2 > /proc/sys/net/ipv6/conf/" name "/accept_ra; ")
                          "")
                      "$B ip link set dev " name " up; ")))
                 (%net-links c)))
     (apply string-append
            (map (lambda (r)
                   (string-append "$B ip route replace " (list-ref r 1) " via " (list-ref r 2) "; "))
                 (%net-items c "network-route")))
     (if (null? (%net-servers c))
         ""
         (string-append
          "$B printf '" (apply string-append (map (lambda (n) (string-append "nameserver " n "\\n")) (%net-servers c)))
          "' > /run/ruix/net/resolv.conf; ")))))

(define (%networking-down c)
  (let ((bb (%busybox)))
    (string-append
     "B=" bb "; "
     (apply string-append
            (map (lambda (n) (string-append "$B ip link delete " n " 2>/dev/null; "))
                 (append (map (lambda (v) (list-ref v 1)) (%net-items c "network-vlan"))
                         (map (lambda (b) (list-ref b 1)) (%net-items c "network-bridge")))))
     (apply string-append
            (map (lambda (i) (string-append "$B ip address flush dev " (list-ref i 1) " 2>/dev/null; "
                                            "$B ip link set dev " (list-ref i 1) " down 2>/dev/null; "))
                 (%net-items c "network-interface")))
     "true")))

;; udhcpc's script for one interface; `dns?`: write the lease's DNS
;; servers to resolv.conf.
(define (%udhcpc-interface-script dns?)
  (let ((bb (%busybox)))
    (string-append
     "#!" bb " sh\n"
     "# Applies udhcpc's lease (written by ruix's networking-service-type).\n"
     "B=" bb "\n"
     "case \"$1\" in\n"
     "  deconfig)\n"
     "    $B ip -4 addr flush dev \"$interface\"\n"
     "    $B ip link set \"$interface\" up ;;\n"
     "  bound|renew)\n"
     "    $B ip -4 addr flush dev \"$interface\"\n"
     "    $B ip addr add \"$ip/${mask:-24}\" dev \"$interface\"\n"
     "    if [ -n \"$router\" ]; then\n"
     "      while $B ip -4 route del default dev \"$interface\" 2>/dev/null; do :; done\n"
     "      for r in $router; do $B ip route add default via \"$r\" dev \"$interface\"; break; done\n"
     "    fi\n"
     (if dns?
         (string-append
          "    : > /run/ruix/net/resolv.conf.new\n"
          "    for d in $dns; do echo \"nameserver $d\" >> /run/ruix/net/resolv.conf.new; done\n"
          "    $B mv /run/ruix/net/resolv.conf.new /run/ruix/net/resolv.conf ;;\n")
         "    ;;\n")
     "esac\n")))

(define networking-service-type
  (service-type
   "networking"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (%busybox)))
          (cons (steelman-service "networking"
                  (list bb "sh" "-c" (%networking-up c))
                  (user "root") (capabilities "net_admin")
                  (writable-paths "/run/ruix/net" "/proc/sys/net")
                  (one-shot)
                  (stop-command bb "sh" "-c" (%networking-down c)))
                (map (lambda (name)
                       (steelman-service (string-append "dhcp-" name)
                         (list bb "udhcpc" "-f" "-i" name "-s" (string-append "/etc/ruix/udhcpc-" name ".script"))
                         (user "root") (capabilities "net_admin" "net_raw" "net_bind_service")
                         (writable-paths "/run/ruix/net") (requirement "networking")))
                     (%net-dhcp-links c))))))
    (service-extension etc-service-type
      (lambda (c)
        (map (lambda (name)
               (etc-file (string-append "/etc/ruix/udhcpc-" name ".script")
                         (%udhcpc-interface-script (null? (%net-servers c))) 493))
             (%net-dhcp-links c))))
    (service-extension activation-service-type (lambda (c) (%resolver-activation))))
   (%refuse-extensions "networking")
   (%refuse-extensions "networking")
   (networking-configuration)))

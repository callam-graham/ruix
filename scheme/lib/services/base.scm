;; Core system services (Phases 16 and 28): networking (static or DHCP),
;; NTP and the system log. Each program is written in Rust: ruix-net
;; (scheme/lib/ruix-base.scm), ntpd-rs (scheme/lib/userland.scm) and
;; steelman. Add `userland` (scheme/lib/userland.scm) to the operating
;; system's definitions. Each service runs sandboxed with only the
;; capabilities it needs.
;;
;;   (service dhcp-client-service-type (dhcp-client "eth0"))
;;   (service static-networking-service-type
;;            (static-networking "eth0" "192.168.1.10/24" "192.168.1.1" (list "192.168.1.1")))
;;   (service ntp-service-type)
;;   (service syslog-service-type)
;;
;; The networking services are named "networking", so others can require
;; it: (requirement "networking"). DNS servers go to /run/ruix/net/resolv.conf,
;; which /etc/resolv.conf points at.
;;
;; Privileged programs (Phase 27): set-user-ID root copies of store
;; programs in /run/privileged/bin, remade at every activation (steelman
;; mounts /run/privileged without nosuid at boot; the store has no
;; set-user-ID files):
;;
;;   (service privileged-program-service-type
;;            (list (privileged-program "name" (file-append "package" "/bin/name"))))
;;
;; Other services may extend it with such lists. Put /run/privileged/bin
;; first on PATH (the desktop session does). passwd and su:
;; account-programs-service-type (scheme/lib/services/accounts.scm).

(define (%ruix-net) (file-append "ruix-base-0.1.0" "/bin/ruix-net"))

(define (privileged-program name file)
  (list "privileged-program" (string-field "program name" name) (string-field "program file" file)))
(define %privileged-bin "/run/privileged/bin")
;; steelman copies the program under a temporary name and renames it, so it
;; is never there without its owner and mode (2541 is 4755 in octal).
(define (%privileged-activation program)
  (activation-copy (caddr program) (string-append %privileged-bin "/" (cadr program)) 2541
                   (owner "root") (group "root")))
(define (%privileged-activations programs)
  (cons (create-directory %privileged-bin 493) (map %privileged-activation programs)))
(define privileged-program-service-type
  (service-type
   "privileged-programs"
   (list (service-extension activation-service-type %privileged-activations))
   %concatenate
   (lambda (programs extra) (append programs extra))
   (list)))

;; NTP with ntpd-rs: it sets the clock as the ntp account (uid 123), keeping
;; only CAP_SYS_TIME.
;;
;;   (service ntp-service-type)                     the servers below
;;   (service ntp-service-type
;;            (ntp-configuration (list "nts.example.org")
;;                               (plain-ntp-servers "192.168.1.1")))
;;
;; Servers are asked over NTS (RFC 8915), which authenticates the time they
;; give; the servers' certificates are checked against ca-certificates'.
;; (plain-ntp-servers ...) adds servers without it, whose answers anyone
;; on the path can forge: for a server of your own network, say. ntpd-rs
;; changes the clock when most servers agree. A machine without a
;; battery-backed clock starts from the time steelman last saved, so the
;; certificates are valid when it asks. (nts-certificate-authority FILE)
;; checks the servers against another PEM file (one's own authority).
(define (plain-ntp-servers . servers) (%option "plain-servers" servers))
(define (nts-certificate-authority file) (%option "nts-authority" (string-field "certificate file" file)))
(define (ntp-configuration servers . options)
  (list "ntp-configuration" (list-field "NTS servers" servers) (%options "ntp-configuration" options)))
(define %default-nts-servers
  ;; Three must agree: any two may be out of reach (some networks drop
  ;; packets as large as NTS's to port 123), and no operator has three.
  (list "time.cloudflare.com" "nts.netnod.se" "virginia.time.system76.com" "paris.time.system76.com"
        "ntppool2.time.nl"))

(define (%ntp-toml c)
  (let* ((nts (list-ref c 1))
         (plain (%get (list-ref c 2) "plain-servers" (list)))
         (count (+ (length nts) (length plain)))
         (source (lambda (mode)
                   (lambda (server)
                     (string-append "\n[[source]]\nmode = \"" mode "\"\naddress = \"" server "\"\n")))))
    (if (= count 0)
        (error "ntp-configuration: no servers")
        (string-append
         "# Written by ruix's ntp-service-type (scheme/lib/services/base.scm).\n"
         "[observability]\n"
         "log-level = \"info\"\n"
         "observation-path = \"/run/ntpd-rs/observe\"\n"
         "\n[synchronization]\n"
         "minimum-agreeing-sources = " (cond ((< count 3) "1") ((= count 3) "2") (else "3")) "\n"
         (apply string-append (map (source "nts") nts))
         (apply string-append (map (source "server") plain))))))

(define ntp-service-type
  (service-type
   "ntp"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "ntpd"
                (list (file-append "ntpd-rs-1.9.0" "/bin/ntp-daemon") "--config" "/etc/ntpd-rs/ntp.toml")
                (user "ntp") (capabilities "sys_time")
                (writable-paths "/run/ntpd-rs")
                (environment-variables
                 (list (list "SSL_CERT_FILE"
                             (%get (list-ref c 2) "nts-authority"
                                   (file-append "ca-certificates-2026-12-03" "/etc/ssl/certs/ca-certificates.crt")))))
                (requirement "networking")))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file "/etc/ntpd-rs/ntp.toml" (%ntp-toml c)))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory "/run/ntpd-rs" 493 (owner "ntp") (group "ntp")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "ntp" 123) (user-account "ntp" 123 "ntp" "/var/empty")))))
   (%refuse-extensions "ntp")
   (%refuse-extensions "ntp")
   (ntp-configuration %default-nts-servers)))

;; The system log: steelman writes what programs send to /dev/log, and the
;; kernel's messages, to /var/log/messages, rotated at `size` KiB with
;; `keep` old files (messages.1 is the newest). A service's own output is
;; in its log (`ruix system log`), not here.
(define (syslog-configuration size keep) (list "syslog-configuration" size keep))

(define syslog-service-type
  (service-type
   "syslog"
   (list
    (service-extension system-log-service-type
      (lambda (c) (list (list (* 1024 (list-ref c 1)) (list-ref c 2))))))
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
;; "dhcp-<interface>", which sets the default route from the lease and
;; keeps the last address over a restart; it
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

;; The configuration file ruix-net reads (crates/net/src/config.rs).
(define (%net-conf c)
  (let ((line (lambda words (string-append (string-join words " ") "\n"))))
    (string-append
     "# Written by ruix's networking services (scheme/lib/services/base.scm).\n"
     (if (%net-forwarding? c) "forwarding\n" "")
     (apply string-append
            (map (lambda (i)
                   (let ((mac (%get (list-ref i 2) "mac" "")))
                     (if (equal? mac "") (line "interface" (list-ref i 1)) (line "interface" (list-ref i 1) mac))))
                 (%net-items c "network-interface")))
     (apply string-append
            (map (lambda (b) (apply line (append (list "bridge" (list-ref b 1)) (list-ref b 2))))
                 (%net-items c "network-bridge")))
     (apply string-append
            (map (lambda (v) (line "vlan" (list-ref v 1) (list-ref v 2) (number->string (list-ref v 3))))
                 (%net-items c "network-vlan")))
     (apply string-append
            (map (lambda (l)
                   (let ((name (car l)) (o (cadr l)))
                     (string-append
                      (let ((m (%get o "mtu" 0))) (if (equal? m 0) "" (line "mtu" name (number->string m))))
                      (apply string-append (map (lambda (a) (line "address" name a)) (%get o "addresses" (list))))
                      (if (equal? (%get o "dhcp" 0) 1) (line "dhcp" name) ""))))
                 (%net-links c)))
     (apply string-append
            (map (lambda (r) (line "route" (list-ref r 1) (list-ref r 2))) (%net-items c "network-route")))
     (apply string-append (map (lambda (n) (line "nameserver" n)) (%net-servers c))))))

;; A networking service type whose value `convert` turns into a
;; networking-configuration.
(define (%networking-type type-name convert default-value)
  (service-type
   type-name
   (list
    (service-extension steelman-root-service-type
      (lambda (v)
        (let ((c (convert v)))
          (cons (steelman-service "networking"
                  (list (%ruix-net) "up" "/etc/ruix/network.conf")
                  (user "root") (capabilities "net_admin")
                  (writable-paths "/run/ruix/net" "/proc/sys/net")
                  (one-shot)
                  (stop-command (%ruix-net) "down" "/etc/ruix/network.conf"))
                (map (lambda (name)
                       ;; It gives up all but CAP_NET_ADMIN once its
                       ;; sockets are open.
                       (steelman-service (string-append "dhcp-" name)
                         (append (list (%ruix-net) "dhcp" name)
                                 (if (null? (%net-servers c)) (list) (list "--no-dns")))
                         (user "root") (capabilities "net_admin" "net_raw" "net_bind_service")
                         (writable-paths "/run/ruix/net") (requirement "networking")))
                     (%net-dhcp-links c))))))
    (service-extension etc-service-type
      (lambda (v) (list (etc-file "/etc/ruix/network.conf" (%net-conf (convert v))))))
    ;; /etc/resolv.conf links to a file the networking services may write.
    (service-extension activation-service-type
      (lambda (v) (list (create-directory "/run/ruix/net" 493)
                        (activation-link "/run/ruix/net/resolv.conf" "/etc/resolv.conf")))))
   (%refuse-extensions type-name)
   (%refuse-extensions type-name)
   default-value))

(define networking-service-type
  (%networking-type "networking" (lambda (c) c) (networking-configuration)))

;; One interface with DHCP.
(define (dhcp-client interface) (list "dhcp-client" interface))
(define dhcp-client-service-type
  (%networking-type "dhcp-client"
                    (lambda (c) (networking-configuration (network-interface (cadr c) (interface-dhcp))))
                    (list)))

;; One interface with a static address, "a.b.c.d/prefix"; no gateway is "".
(define (static-networking interface address gateway nameservers)
  (list "static-networking" interface address gateway nameservers))
(define static-networking-service-type
  (%networking-type "static-networking"
                    (lambda (c)
                      (apply networking-configuration
                             (append
                              (list (network-interface (list-ref c 1) (interface-addresses (list-ref c 2))))
                              (if (equal? (list-ref c 3) "") (list) (list (network-route "default" (list-ref c 3))))
                              (if (null? (list-ref c 4)) (list) (list (apply name-servers (list-ref c 4)))))))
                    (list)))

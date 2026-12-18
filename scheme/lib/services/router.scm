;; DHCP and DNS for a router's networks (Phase 25): dnsmasq and Unbound,
;; from scheme/lib/network-services.scm (add `network-services` to the
;; operating system's definitions).
;;
;;   (service unbound-service-type
;;            (unbound-configuration
;;             (unbound-listen "127.0.0.1@5335")))
;;   (service dnsmasq-service-type
;;            (dnsmasq-configuration
;;             (dnsmasq-interfaces "lan" "iot")
;;             (dhcp-range "192.168.10.100" "192.168.10.200" "12h")
;;             (dhcp-range "192.168.20.100" "192.168.20.200" "12h")
;;             (dhcp-host "aa:bb:cc:dd:ee:ff" "192.168.10.5" "nas")
;;             (router-advertisements "lan")
;;             (local-domain "home.arpa")
;;             (dns-upstream "127.0.0.1#5335")))
;;
;; dnsmasq (the service "dnsmasq", as the dnsmasq account, uid 125) hands
;; out addresses on its interfaces and answers their DNS queries: names of
;; the LAN's machines (from their leases and dhcp-host) under the local
;; domain, everything else from its upstream. With (router-advertisements
;; "lan"), machines on lan configure IPv6 addresses from lan's prefixes
;; (SLAAC). Leases are kept in /var/lib/dnsmasq. It extends the firewall:
;; DHCP, DHCPv6, DNS and router solicitations on its interfaces.
;;
;; Unbound (the service "unbound", as the unbound account, uid 126) is a
;; recursive resolver validating DNSSEC: it asks the root servers and
;; down, not the ISP. By default it listens on 127.0.0.1 and ::1 port 53;
;; dnsmasq can use it as its upstream (above), or it can serve networks
;; directly (unbound-listen and unbound-allow). (unbound-forward-tls
;; "9.9.9.9@853#dns.quad9.net" ...) instead sends every query over TLS to
;; those resolvers. Its root trust anchor starts from the root zone's key
;; signing keys (KSK-2017 and KSK-2024) and is kept up to date in
;; /var/lib/unbound/root.key (RFC 5011).

(import "network.scm")

(define %dnsmasq "dnsmasq-2.93")
(define %unbound "unbound-1.26.3")
(define router-busybox "busybox-1.38.0")
(define %unbound-ca-certificates "ca-certificates-2026-12-03")

;; --- dnsmasq.

(define (dnsmasq-interfaces . names) (list "interfaces" names))
;; start, end, lease time ("12h"); the network is the interface's that
;; holds the range.
(define (dhcp-range start end lease) (list "dhcp-range" (string-append start "," end "," lease)))
(define (dhcp-host mac address name)
  (list "dhcp-host" (string-append (string-field "MAC address" mac) "," address "," name)))
(define (router-advertisements . names) (list "ra" names))
(define (local-domain name) (list "domain" (string-field "local domain" name)))
;; "address" or "address#port"
(define (dns-upstream . servers) (list "upstream" servers))
;; Only DHCP: no DNS (port 0); `servers` are announced to clients as
;; their DNS servers instead.
(define (dnsmasq-without-dns . servers) (list "no-dns" servers))
;; A raw line of dnsmasq.conf.
(define (dnsmasq-option text) (list "raw" (string-field "dnsmasq option" text)))

(define %dnsmasq-items
  (list "interfaces" "dhcp-range" "dhcp-host" "ra" "domain" "upstream" "no-dns" "raw"))
(define (%dnsmasq-item i)
  (if (and (list? i) (member (car i) %dnsmasq-items))
      i
      (error "dnsmasq-configuration: expected dnsmasq-interfaces, dhcp-range, dhcp-host, router-advertisements, local-domain, dns-upstream, dnsmasq-without-dns or dnsmasq-option")))
(define (dnsmasq-configuration . items)
  (let ((items (map %dnsmasq-item items)))
    (if (null? (filter (lambda (i) (equal? (car i) "interfaces")) items))
        (error "dnsmasq-configuration: (dnsmasq-interfaces ...) is required")
        (list "dnsmasq-configuration" items))))

(define (%dm-all c tag) (map cadr (filter (lambda (i) (equal? (car i) tag)) (cadr c))))
(define (%dm-lists c tag) (apply append (%dm-all c tag)))
(define (%dm-dns? c) (null? (%dm-all c "no-dns")))

(define (%dnsmasq-conf c)
  (let ((lines
         (append
          ;; Not loopback, which --interface otherwise adds: Unbound may
          ;; listen there.
          (list "pid-file=" "bind-dynamic" "except-interface=lo" "dhcp-authoritative"
                "dhcp-leasefile=/var/lib/dnsmasq/leases")
          (map (lambda (n) (string-append "interface=" n)) (%dm-lists c "interfaces"))
          (if (%dm-dns? c)
              (append (list "no-resolv" "no-hosts" "domain-needed" "bogus-priv")
                      (map (lambda (s) (string-append "server=" s)) (%dm-lists c "upstream"))
                      (apply append
                             (map (lambda (d) (list (string-append "domain=" d)
                                                    (string-append "local=/" d "/")))
                                  (%dm-all c "domain"))))
              (cons "port=0"
                    (if (null? (%dm-lists c "no-dns"))
                        (list)
                        (list (string-append "dhcp-option=option:dns-server,"
                                             (string-join (%dm-lists c "no-dns") ","))))))
          (map (lambda (r) (string-append "dhcp-range=" r)) (%dm-all c "dhcp-range"))
          (map (lambda (h) (string-append "dhcp-host=" h)) (%dm-all c "dhcp-host"))
          (if (null? (%dm-lists c "ra")) (list) (list "enable-ra"))
          (map (lambda (n) (string-append "dhcp-range=::,constructor:" n ",ra-stateless,ra-names"))
               (%dm-lists c "ra"))
          (%dm-all c "raw"))))
    (string-append "# Written by ruix's dnsmasq-service-type (scheme/lib/services/router.scm).\n"
                   (apply string-append (map (lambda (l) (string-append l "\n")) lines)))))

(define dnsmasq-service-type
  (service-type
   "dnsmasq"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "dnsmasq"
                (list (file-append %dnsmasq "/sbin/dnsmasq") "--keep-in-foreground"
                      "--log-facility=-" "--user=dnsmasq" "--group=dnsmasq"
                      "--conf-file=/etc/dnsmasq.conf")
                (user "dnsmasq") (group "dnsmasq")
                (capabilities "net_bind_service" "net_raw" "net_admin")
                (writable-paths "/var/lib/dnsmasq")
                (requirement "networking")))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file "/etc/dnsmasq.conf" (%dnsmasq-conf c)))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory "/var/lib/dnsmasq" 448 (owner "dnsmasq") (group "dnsmasq")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "dnsmasq" 125) (user-account "dnsmasq" 125 "dnsmasq" "/var/empty"))))
    (service-extension firewall-service-type
      (lambda (c)
        (apply append
               (map (lambda (n)
                      (on-interface n
                        (allow-udp 67 547)
                        (if (%dm-dns? c) (allow-udp 53) (list))
                        (if (%dm-dns? c) (allow-tcp 53) (list))
                        (nft-rule "icmpv6 type nd-router-solicit accept")))
                    (%dm-lists c "interfaces"))))))
   (%refuse-extensions "dnsmasq")
   (%refuse-extensions "dnsmasq")
   (list)))

;; --- Unbound.

;; "address" or "address@port"
(define (unbound-listen . addresses) (list "listen" addresses))
;; Networks allowed to query (the loopback networks always are).
(define (unbound-allow . networks) (list "allow" networks))
;; Forward every query over TLS: "address@853#name" (the name is checked
;; against the resolver's certificate).
(define (unbound-forward-tls . servers) (list "forward-tls" servers))
;; A raw line of the server: section.
(define (unbound-option text) (list "raw" (string-field "unbound option" text)))

(define (%unbound-item i)
  (if (and (list? i) (member (car i) (list "listen" "allow" "forward-tls" "raw")))
      i
      (error "unbound-configuration: expected unbound-listen, unbound-allow, unbound-forward-tls or unbound-option")))
(define (unbound-configuration . items) (list "unbound-configuration" (map %unbound-item items)))

(define (%ub-lists c tag) (apply append (map cadr (filter (lambda (i) (equal? (car i) tag)) (cadr c)))))
(define (%ub-listen c)
  (let ((l (%ub-lists c "listen"))) (if (null? l) (list "127.0.0.1" "::1") l)))
(define %root-anchor
  (string-append
   "; The root zone's key signing keys (IANA root-anchors.xml): KSK-2017 and KSK-2024.\n"
   ". IN DS 20326 8 2 E06D44B80B8F1D39A95C0B0D7C65D08458E880409BBC683457104237C7F8EC8D\n"
   ". IN DS 38696 8 2 683D2D0ACB8C9B712A1948B27F741219298D0A450D612C483AF444A4C0FB2B16\n"))

(define (%unbound-conf c)
  (let ((q (lambda (s) (string-append "\"" s "\""))))
    (string-append
     "# Written by ruix's unbound-service-type (scheme/lib/services/router.scm).\n"
     "server:\n"
     "    username: \"\"\n"
     "    chroot: \"\"\n"
     "    directory: \"/var/lib/unbound\"\n"
     "    pidfile: \"\"\n"
     "    do-daemonize: no\n"
     "    use-syslog: no\n"
     "    logfile: \"\"\n"
     "    hide-identity: yes\n"
     "    hide-version: yes\n"
     "    prefetch: yes\n"
     "    qname-minimisation: yes\n"
     "    harden-dnssec-stripped: yes\n"
     "    auto-trust-anchor-file: \"/var/lib/unbound/root.key\"\n"
     "    access-control: 127.0.0.0/8 allow\n"
     "    access-control: ::1/128 allow\n"
     (apply string-append
            (map (lambda (a) (string-append "    interface: " a "\n")) (%ub-listen c)))
     (apply string-append
            (map (lambda (n) (string-append "    access-control: " n " allow\n")) (%ub-lists c "allow")))
     (apply string-append
            (map (lambda (i) (string-append "    " (cadr i) "\n"))
                 (filter (lambda (i) (equal? (car i) "raw")) (cadr c))))
     (if (null? (%ub-lists c "forward-tls"))
         ""
         (string-append
          "    tls-cert-bundle: \"" (file-append %unbound-ca-certificates "/etc/ssl/certs/ca-certificates.crt") "\"\n"
          "forward-zone:\n"
          "    name: \".\"\n"
          "    forward-tls-upstream: yes\n"
          (apply string-append
                 (map (lambda (s) (string-append "    forward-addr: " s "\n")) (%ub-lists c "forward-tls"))))))))

(define unbound-service-type
  (service-type
   "unbound"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (file-append router-busybox "/bin/busybox")))
          (list (steelman-service "unbound"
                  (list bb "sh" "-c"
                        (string-append
                         "[ -s /var/lib/unbound/root.key ] || " bb
                         " cp /etc/unbound/root-anchor /var/lib/unbound/root.key; exec "
                         (file-append %unbound "/sbin/unbound") " -d -p -c /etc/unbound/unbound.conf"))
                  (user "unbound") (group "unbound")
                  (capabilities "net_bind_service")
                  (writable-paths "/var/lib/unbound")
                  (requirement "networking"))))))
    (service-extension etc-service-type
      (lambda (c)
        (list (etc-file "/etc/unbound/unbound.conf" (%unbound-conf c))
              (etc-file "/etc/unbound/root-anchor" %root-anchor))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory "/var/lib/unbound" 448 (owner "unbound") (group "unbound")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "unbound" 126) (user-account "unbound" 126 "unbound" "/var/empty")))))
   (%refuse-extensions "unbound")
   (%refuse-extensions "unbound")
   (unbound-configuration)))

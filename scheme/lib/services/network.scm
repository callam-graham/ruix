;; Network security services (Phase 24): a declarative nftables firewall,
;; WireGuard tunnels, and Rosenpass's post-quantum key exchange for them.
;; The packages are in scheme/lib/network-security.scm, which the
;; operating system's definitions must include, and the kernel must have
;; nf_tables and WireGuard (linux-6.12.121-server).
;;
;;   (service firewall-service-type
;;            (firewall-configuration
;;             (allow-tcp 22)
;;             (on-interface "wg0" (allow-tcp 9100))
;;             (from-addresses (list "192.168.1.0/24") (allow-tcp 8080))))
;;
;; The firewall drops what it does not allow: incoming packets other than
;; replies (connection tracking), loopback, essential ICMP and ICMPv6, DHCP
;; replies, and the rules given; forwarded packets other than replies and
;; the forward rules; outgoing packets are allowed.
;;
;; A router (Phase 25) adds forward rules, NAT and port forwards:
;;
;;   (firewall-configuration
;;    (on-interface "lan" (allow-udp 53 67) (allow-tcp 22 53))
;;    (forward (on-interface "lan" (to-interface "wan" (allow-all)))
;;             (on-interface "wg0" (allow-all)))
;;    (masquerade "wan")
;;    (port-forward "wan" "tcp" 443 "192.168.10.5"))
;;
;; Dropped packets are logged (rate-limited) to the kernel log
;; with the prefix "ruix-firewall: ". Other service types add rules by
;; extending firewall-service-type (wireguard-service-type opens its UDP
;; ports). The ruleset is /etc/nftables.conf, loaded atomically at boot,
;; before any service starts, and at every switch; if it cannot be loaded
;; the fallback ruleset (/etc/nftables-fallback.conf: loopback and replies
;; only) is loaded instead, so the machine fails closed.
;;
;;   (service wireguard-service-type
;;            (wireguard-interface "wg0" (list "10.77.0.1/24") 51820
;;              (list (wireguard-peer "b" "<b's WireGuard public key>" (list "10.77.0.2/32")
;;                                    (peer-endpoint "192.168.77.2:51820")
;;                                    (rosenpass-peer b-rosenpass-key "192.168.77.2:9999")))
;;              (rosenpass-port 9999)))
;;
;; Every peer needs a post-quantum preshared key, and the interface is
;; refused at evaluation without one: either Rosenpass's (below) or a
;; static one, (preshared-key), the secret
;; /run/secrets/wireguard/<interface>/<peer>.psk, for devices that cannot
;; run Rosenpass, such as phones. `ruix wireguard peer` makes such a
;; device's keys and configuration (and a QR code for phone apps).
;;
;;   (wireguard-peer "phone" "<the phone's public key>" (list "10.77.0.3/32")
;;                   (preshared-key))
;;
;; The interface's private key is the secret
;; /run/secrets/wireguard/<interface>.key (`wg genkey`), sent with `ruix
;; deploy --secrets`. With (rosenpass-port N), Rosenpass runs for the
;; interface as the rosenpass account, exchanging a post-quantum key
;; (Classic McEliece and Kyber) with every peer that has a
;; (rosenpass-peer KEY ENDPOINT) and setting it, every two minutes, as
;; WireGuard's preshared key for that peer; until the first exchange each
;; such peer has a random preshared key, so no traffic passes without the
;; post-quantum key. Its keys (`rosenpass gen-keys --secret-key S
;; --public-key P`) are the secrets /run/secrets/rosenpass-<interface>/
;; secret-key and public-key; a peer's public key (524160 bytes) is given
;; as its base64 text (`base64 -w0 P`, read with include-text).
;;
;; A peer may be named by host name (a router at home, found by dynamic
;; DNS: dynamic-dns-service-type):
;;
;;   (wireguard-peer "home" "<the router's public key>" (list "10.77.0.0/24")
;;                   (peer-endpoint "vpn.example.org:51820")
;;                   (rosenpass-peer home-rosenpass-key "vpn.example.org:9999")
;;                   (persistent-keepalive 25))
;;
;; WireGuard and Rosenpass look host names up only once, so the service
;; "wireguard-<interface>-endpoints" (`ruix wireguard watch`) looks them
;; up again every 30 seconds ((endpoint-refresh-interval N) on the
;; interface) while the peer has no recent handshake, changes the peer's
;; endpoint when its address moved, and restarts Rosenpass when its
;; peer's address changed. The interface comes up without these
;; endpoints (not waiting for DNS); the service sets them.

(define network-busybox "busybox-1.38.0")
(define (%nbb) (file-append network-busybox "/bin/busybox"))
(define %nftables-package "nftables-1.1.7")
(define %wireguard-tools-package "wireguard-tools-1.0.20260223")
(define %rosenpass-package "rosenpass-0.2.3")
(define (%nft) (file-append %nftables-package "/sbin/nft"))
(define (%wg) (file-append %wireguard-tools-package "/bin/wg"))

;; --- The firewall.

;; Rules: each is a list of nft rule lines (strings).
(define (%ports ports)
  (if (= (length ports) 1)
      (number->string (car ports))
      (string-append "{ " (string-join (map number->string ports) ", ") " }")))
(define (allow-tcp . ports) (list (string-append "tcp dport " (%ports ports) " accept")))
(define (allow-udp . ports) (list (string-append "udp dport " (%ports ports) " accept")))
;; A raw nft rule line, for what the forms above do not cover.
(define (nft-rule text) (list (string-field "nft rule" text)))
;; A rule line is a string (the input chain) or (chain line), for the
;; forward chain and the NAT chains; prefixes apply to both.
(define (%prefix-rules prefix rules)
  (map (lambda (line)
         (if (string? line)
             (string-append prefix " " line)
             (list (car line) (string-append prefix " " (cadr line)))))
       (apply append rules)))
(define (%in-chain chain rules)
  (map (lambda (line) (list chain (if (string? line) line (cadr line)))) (apply append rules)))
(define (on-interface name . rules)
  (%prefix-rules (string-append "iifname \"" (string-field "interface" name) "\"") rules))
;; Only packets leaving by this interface (for forward rules).
(define (to-interface name . rules)
  (%prefix-rules (string-append "oifname \"" (string-field "interface" name) "\"") rules))
;; Accept whatever the enclosing forms match.
(define (allow-all) (list "accept"))
;; Rules for forwarded packets (a router): (forward (on-interface "lan"
;; (to-interface "wan" (allow-all)))). Replies are always forwarded.
(define (forward . rules) (%in-chain "forward" rules))
;; Masquerade (source NAT) what leaves by `interface`.
(define (masquerade interface)
  (list (list "postrouting" (string-append "oifname \"" (string-field "interface" interface) "\" masquerade"))))
;; Forward `port` arriving on `interface` to `address`:`to-port`
;; (`protocol` is "tcp" or "udp"), and let it through the forward chain.
(define (port-forward interface protocol port address . to-port)
  (let* ((to (if (null? to-port) port (car to-port)))
         (v6 (%contains-colon? address))
         (family (if v6 "ip6" "ip"))
         (target (if v6 (string-append "[" address "]:" (number->string to))
                     (string-append address ":" (number->string to)))))
    (if (not (member protocol (list "tcp" "udp"))) (error "port-forward: protocol must be \"tcp\" or \"udp\""))
    (list (list "prerouting"
                (string-append "iifname \"" (string-field "interface" interface) "\" " protocol
                               " dport " (number->string port) " dnat " family " to " target))
          (list "forward"
                (string-append "iifname \"" interface "\" " family " daddr " address " " protocol
                               " dport " (number->string to) " ct status dnat accept")))))
(define (%contains-colon? text)
  (let loop ((i 0))
    (cond ((= i (string-length text)) #f)
          ((equal? (substring text i (+ i 1)) ":") #t)
          (else (loop (+ i 1))))))
;; Only from these addresses or networks (IPv4 and IPv6 may be mixed).
(define (from-addresses addresses . rules)
  (let ((v4 (filter (lambda (a) (not (%contains-colon? a))) addresses))
        (v6 (filter %contains-colon? addresses))
        (set (lambda (items) (string-append "{ " (string-join items ", ") " }"))))
    (append (if (null? v4) (list) (%prefix-rules (string-append "ip saddr " (set v4)) rules))
            (if (null? v6) (list) (%prefix-rules (string-append "ip6 saddr " (set v6)) rules)))))

(define (firewall-configuration . rules) (list "firewall-configuration" (apply append rules)))

(define (%lines-indented lines)
  (apply string-append (map (lambda (l) (string-append "        " l "\n")) lines)))

(define (%chain-lines rules chain)
  (map cadr (filter (lambda (r) (and (list? r) (equal? (car r) chain))) rules)))

(define (%ruleset all-rules)
  (let* ((rules (filter string? all-rules))
         (forward-rules (%chain-lines all-rules "forward"))
         (pre (%chain-lines all-rules "prerouting"))
         (post (%chain-lines all-rules "postrouting")))
  (string-append
   "# Written by ruix's firewall-service-type (scheme/lib/services/network.scm).\n"
   "flush ruleset\n"
   "table inet ruix-firewall {\n"
   "    chain input {\n"
   "        type filter hook input priority filter; policy drop;\n"
   (%lines-indented
    (append
     (list "ct state established,related accept"
           "ct state invalid drop"
           "iif \"lo\" accept"
           "icmp type { echo-request, destination-unreachable, time-exceeded, parameter-problem } accept"
           "icmpv6 type { echo-request, destination-unreachable, packet-too-big, time-exceeded, parameter-problem, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert } accept"
           ;; DHCP's replies are not tracked as replies (the request was a
           ;; broadcast).
           "udp sport 67 udp dport 68 accept")
     rules
     (list "limit rate 10/second burst 20 packets log prefix \"ruix-firewall: \" level info")))
   "    }\n"
   "    chain forward {\n"
   "        type filter hook forward priority filter; policy drop;\n"
   (%lines-indented
    (append
     (list "ct state established,related accept"
           "ct state invalid drop")
     forward-rules
     (if (null? forward-rules)
         (list)
         (list "limit rate 10/second burst 20 packets log prefix \"ruix-firewall-forward: \" level info"))))
   "    }\n"
   "    chain output {\n"
   "        type filter hook output priority filter; policy accept;\n"
   "    }\n"
   (if (null? pre)
       ""
       (string-append "    chain prerouting {\n"
                      "        type nat hook prerouting priority dstnat; policy accept;\n"
                      (%lines-indented pre)
                      "    }\n"))
   (if (null? post)
       ""
       (string-append "    chain postrouting {\n"
                      "        type nat hook postrouting priority srcnat; policy accept;\n"
                      (%lines-indented post)
                      "    }\n"))
   "}\n")))

(define %fallback-ruleset
  (string-append
   "# Loaded when /etc/nftables.conf could not be: loopback and replies only.\n"
   "flush ruleset\n"
   "table inet ruix-firewall {\n"
   "    chain input {\n"
   "        type filter hook input priority filter; policy drop;\n"
   "        ct state established,related accept\n"
   "        iif \"lo\" accept\n"
   "    }\n"
   "    chain forward {\n"
   "        type filter hook forward priority filter; policy drop;\n"
   "    }\n"
   "}\n"))

(define firewall-service-type
  (service-type
   "firewall"
   (list
    (service-extension etc-service-type
      (lambda (c)
        (list (etc-file "/etc/nftables.conf" (%ruleset (cadr c)))
              (etc-file "/etc/nftables-fallback.conf" %fallback-ruleset))))
    (service-extension activation-service-type
      (lambda (c)
        (let ((bb (%nbb)) (nft (%nft)))
          (list (activation-program "firewall"
                  (list bb "sh" "-c"
                        (string-append
                         nft " -f /etc/nftables.conf && exit 0; "
                         "echo 'ruix-firewall: /etc/nftables.conf did not load; loading the fallback ruleset' >&2; "
                         nft " -f /etc/nftables-fallback.conf; exit 1"))))))))
   ;; Extensions are lists of rules, appended after the configuration's.
   (lambda (extensions) (apply append extensions))
   (lambda (c rules) (list "firewall-configuration" (append (cadr c) rules)))
   (firewall-configuration)))

;; --- WireGuard and Rosenpass.

(define (peer-endpoint address) (%option "endpoint" (string-field "endpoint" address)))
(define (persistent-keepalive seconds) (%option "keepalive" seconds))
;; `public-key-base64`: the peer's Rosenpass public key as base64 text.
;; Without an endpoint (a roaming machine, whose address is not known)
;; Rosenpass only answers the peer, at the address its messages come from.
(define (rosenpass-peer public-key-base64 . endpoint)
  (%option "rosenpass" (list (string-field "Rosenpass public key" public-key-base64)
                             (if (null? endpoint) "" (string-field "Rosenpass endpoint" (car endpoint))))))
;; The peer's static preshared key: the secret
;; /run/secrets/wireguard/<interface>/<peer>.psk (`wg genpsk`, or `ruix
;; wireguard peer`), for peers that cannot run Rosenpass (phones).
(define (preshared-key) (%option "psk" 1))
;; A WireGuard key: 32 bytes in base64 (44 characters ending in "="); it
;; goes into the service's shell command, so nothing else is accepted.
(define %base64-chars "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/")
(define (%base64-char? c) (string-contains? %base64-chars c))
(define (%wireguard-key who key)
  (if (and (string? key) (= (string-length key) 44)
           (equal? (substring key 43 44) "=")
           (null? (filter (lambda (i) (not (%base64-char? (substring key i (+ i 1))))) (range 0 43))))
      key
      (error (string-append who ": expected a WireGuard public key (44 characters of base64, as wg pubkey prints)"))))
(define (wireguard-peer name public-key allowed-ips . options)
  (list "wireguard-peer" (string-field "peer name" name)
        (%wireguard-key (string-append "wireguard-peer " name) public-key)
        (list-field "allowed IPs" allowed-ips)
        (%options (string-append "wireguard-peer " name) options)))
(define (rosenpass-port port) (%option "rosenpass-port" port))
;; How often (seconds, default 30) peers named by host name are looked up
;; again while they have no recent handshake (`ruix wireguard watch`).
(define (endpoint-refresh-interval seconds) (%option "endpoint-refresh" seconds))
(define (rosenpass-listen-address address) (%option "rosenpass-listen" (string-field "listen address" address)))
;; Every peer needs a post-quantum preshared key: Rosenpass's (the
;; interface has a rosenpass-port) or a static one (preshared-key).
(define (%check-peer-keys name peers options)
  (map
   (lambda (p)
     (let* ((o (list-ref p 4))
            (rp (not (equal? (%get o "rosenpass" "") "")))
            (psk (equal? (%get o "psk" 0) 1))
            (who (string-append "wireguard-interface " name ", peer " (list-ref p 1) ": ")))
       (cond ((and rp psk) (error (string-append who "give either (rosenpass-peer ...) or (preshared-key), not both")))
             ((and (not rp) (not psk))
              (error (string-append who "every peer needs a post-quantum preshared key: (rosenpass-peer ...) or (preshared-key)")))
             ((and rp (equal? (%get options "rosenpass-port" 0) 0))
              (error (string-append who "(rosenpass-peer ...) needs the interface's (rosenpass-port N)")))
             (else p))))
   peers))
(define (wireguard-interface name addresses port peers . options)
  (let ((opts (%options (string-append "wireguard-interface " name) options)))
    (list "wireguard-interface" (string-field "interface" name) (list-field "addresses" addresses)
          port (list-field "peers" (%check-peer-keys name peers opts)) opts)))

(define (%wg-name c) (list-ref c 1))
(define (%wg-addresses c) (list-ref c 2))
(define (%wg-port c) (list-ref c 3))
(define (%wg-peers c) (list-ref c 4))
(define (%wg-opts c) (list-ref c 5))
(define (%peer-name p) (list-ref p 1))
(define (%peer-key p) (list-ref p 2))
(define (%peer-ips p) (list-ref p 3))
(define (%peer-opts p) (list-ref p 4))
(define (%psk-peers c) (filter (lambda (p) (equal? (%get (%peer-opts p) "psk" 0) 1)) (%wg-peers c)))
(define (%peer-psk c p) (string-append "/run/secrets/wireguard/" (%wg-name c) "/" (%peer-name p) ".psk"))
(define (%rosenpass-peers c)
  (filter (lambda (p) (not (equal? (%get (%peer-opts p) "rosenpass" "") ""))) (%wg-peers c)))
(define (%uses-rosenpass? c) (not (equal? (%get (%wg-opts c) "rosenpass-port" 0) 0)))
(define (%wg-key c) (string-append "/run/secrets/wireguard/" (%wg-name c) ".key"))
;; An endpoint naming its host (vpn.example.org:51820) rather than an
;; address (192.0.2.1:51820, [2001:db8::1]:51820).
(define %letters "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")
(define (%hostname-endpoint? e)
  (and (not (equal? e ""))
       (not (equal? (substring e 0 1) "["))
       (not (null? (filter (lambda (i) (string-contains? %letters (substring e i (+ i 1))))
                           (range 0 (string-length e)))))))
(define (%named-peers c)
  (filter (lambda (p) (%hostname-endpoint? (%get (%peer-opts p) "endpoint" ""))) (%wg-peers c)))
(define (%named-rosenpass-peers c)
  (filter (lambda (p) (%hostname-endpoint? (cadr (%get (%peer-opts p) "rosenpass" ""))))
          (%rosenpass-peers c)))
(define (%watches-endpoints? c)
  (not (and (null? (%named-peers c)) (null? (%named-rosenpass-peers c)))))
(define (%rp-name c) (string-append "rosenpass-" (%wg-name c)))
(define (%rp-secrets c) (string-append "/run/secrets/" (%rp-name c)))
(define (%rp-state c) (string-append "/run/" (%rp-name c)))
(define (%rp-etc c) (string-append "/etc/" (%rp-name c)))

;; The one-shot service bringing the interface up: the interface, its
;; key and port, its peers (a random preshared key for Rosenpass's), its
;; addresses, and routes to the peers' allowed IPs.
(define (%wg-up c)
  (let* ((bb (%nbb)) (wg (%wg)) (dev (%wg-name c)))
    (string-append
     bb " ip link delete " dev " 2>/dev/null; set -e; "
     bb " ip link add " dev " type wireguard; "
     wg " set " dev " private-key " (%wg-key c) " listen-port " (number->string (%wg-port c)) "; "
     (apply string-append
            (map (lambda (p)
                   (let ((o (%peer-opts p)))
                     (string-append
                      wg " set " dev " peer " (%peer-key p)
                      " allowed-ips " (string-join (%peer-ips p) ",")
                      (let ((e (%get o "endpoint" "")))
                        (if (or (equal? e "") (%hostname-endpoint? e)) "" (string-append " endpoint " e)))
                      (let ((k (%get o "keepalive" 0)))
                        (if (equal? k 0) "" (string-append " persistent-keepalive " (number->string k))))
                      "; "
                      (if (equal? (%get o "psk" 0) 1)
                          (string-append wg " set " dev " peer " (%peer-key p) " preshared-key " (%peer-psk c p) "; ")
                          "")
                      (if (equal? (%get o "rosenpass" "") "")
                          ""
                          (string-append bb " head -c 32 /dev/urandom | " bb " base64 | "
                                         wg " set " dev " peer " (%peer-key p) " preshared-key /dev/stdin; ")))))
                 (%wg-peers c)))
     (apply string-append
            (map (lambda (a) (string-append bb " ip address add " a " dev " dev "; ")) (%wg-addresses c)))
     bb " ip link set " dev " up; "
     (apply string-append
            (map (lambda (ip) (string-append bb " ip route replace " ip " dev " dev "; "))
                 (apply append (map %peer-ips (%wg-peers c))))))))

(define (%toml-string s) (string-append "\"" s "\""))
(define (%rp-config c)
  (let ((opts (%wg-opts c)))
    (string-append
     "# Written by ruix's wireguard-service-type (scheme/lib/services/network.scm).\n"
     "public_key = " (%toml-string (string-append (%rp-secrets c) "/public-key")) "\n"
     "secret_key = " (%toml-string (string-append (%rp-secrets c) "/secret-key")) "\n"
     "listen = [" (%toml-string (string-append (%get opts "rosenpass-listen" "0.0.0.0") ":"
                                               (number->string (%get opts "rosenpass-port" 0))))
     "]\n"
     "verbosity = \"Verbose\"\n"
     (apply string-append
            (map (lambda (p)
                   (string-append
                    "\n[[peers]]\n"
                    "public_key = " (%toml-string (string-append (%rp-state c) "/" (%peer-name p) ".pk")) "\n"
                    (let ((e (cadr (%get (%peer-opts p) "rosenpass" ""))))
                      (if (equal? e "") "" (string-append "endpoint = " (%toml-string e) "\n")))
                    "device = " (%toml-string (%wg-name c)) "\n"
                    "peer = " (%toml-string (%peer-key p)) "\n"))
                 (%rosenpass-peers c))))))

;; Rosenpass: decode the peers' public keys, then exchange keys.
(define (%rp-start c)
  (let ((bb (%nbb)))
    (string-append
     "set -e; "
     (apply string-append
            (map (lambda (p)
                   (string-append bb " base64 -d < " (%rp-etc c) "/" (%peer-name p) ".pk.b64 > "
                                  (%rp-state c) "/" (%peer-name p) ".pk; "))
                 (%rosenpass-peers c)))
     "exec " (file-append %rosenpass-package "/bin/rosenpass") " exchange-config " (%rp-etc c) "/config.toml")))

(define wireguard-service-type
  (service-type
   "wireguard"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (%nbb)) (dev (%wg-name c)))
          (append
           (list (steelman-service (string-append "wireguard-" dev)
                   (list bb "sh" "-c" (%wg-up c))
                   (user "root") (capabilities "net_admin") (one-shot)
                   (apply secrets (cons (%wg-key c) (map (lambda (p) (%peer-psk c p)) (%psk-peers c))))
                   (requirement "networking")
                   (stop-command bb "ip" "link" "delete" dev)))
           (if (%uses-rosenpass? c)
               (list (steelman-service (%rp-name c)
                       (list bb "sh" "-c" (%rp-start c))
                       (user "rosenpass") (capabilities "net_admin")
                       (environment-variables
                        (list (list "PATH" (string-append (file-append %wireguard-tools-package "/bin")
                                                          ":" (file-append network-busybox "/bin")))
                              (list "RUST_LOG" "info")))
                       (writable-paths (%rp-state c))
                       (secrets (string-append (%rp-secrets c) "/secret-key")
                                (string-append (%rp-secrets c) "/public-key"))
                       (requirement (string-append "wireguard-" dev))))
               (list))
           (if (%watches-endpoints? c)
               (list (steelman-service (string-append "wireguard-" dev "-endpoints")
                       (append
                        (list "/sbin/ruix" "wireguard" "watch" dev "--wg" (%wg)
                              "--interval" (number->string (%get (%wg-opts c) "endpoint-refresh" 30)))
                        (apply append (map (lambda (p) (list "--peer" (%peer-key p) (%get (%peer-opts p) "endpoint" "")))
                                           (%named-peers c)))
                        (apply append (map (lambda (p) (list "--rosenpass" (%rp-name c)
                                                             (cadr (%get (%peer-opts p) "rosenpass" ""))))
                                           (%named-rosenpass-peers c))))
                       (user "root") (capabilities "net_admin")
                       (requirement (string-append "wireguard-" dev))))
               (list))))))
    (service-extension secret-service-type
      (lambda (c)
        (append (list (secret (%wg-key c) "root" "root" 256))
                (map (lambda (p) (secret (%peer-psk c p) "root" "root" 256)) (%psk-peers c))
                (if (%uses-rosenpass? c)
                    (list (secret (string-append (%rp-secrets c) "/secret-key") "rosenpass" "rosenpass" 256)
                          (secret (string-append (%rp-secrets c) "/public-key") "rosenpass" "rosenpass" 256))
                    (list)))))
    (service-extension etc-service-type
      (lambda (c)
        (if (%uses-rosenpass? c)
            (cons (etc-file (string-append (%rp-etc c) "/config.toml") (%rp-config c))
                  (map (lambda (p)
                         (etc-file (string-append (%rp-etc c) "/" (%peer-name p) ".pk.b64")
                                   (car (%get (%peer-opts p) "rosenpass" ""))))
                       (%rosenpass-peers c)))
            (list))))
    (service-extension activation-service-type
      (lambda (c)
        (if (%uses-rosenpass? c)
            (list (create-directory (%rp-state c) 448 (owner "rosenpass") (group "rosenpass")))
            (list))))
    (service-extension account-service-type
      (lambda (c)
        (if (%uses-rosenpass? c)
            (list (user-group "rosenpass" 124) (user-account "rosenpass" 124 "rosenpass" "/var/empty"))
            (list))))
    (service-extension firewall-service-type
      (lambda (c)
        (append (allow-udp (%wg-port c))
                (if (%uses-rosenpass? c) (allow-udp (%get (%wg-opts c) "rosenpass-port" 0)) (list))))))
   (%refuse-extensions "wireguard")
   (%refuse-extensions "wireguard")
   (list)))

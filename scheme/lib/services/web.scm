;; Web services (Phase 22): the reverse proxy and the ACME client, each in
;; its own container. The proxy (ruix-proxy) terminates TLS 1.3 with
;; post-quantum key exchange and forwards each host's requests to its
;; backend, normally a Unix socket in a directory the backend's container
;; writes, so backends need no network. Its certificates come from the
;; ACME client (ruix-acme), which proves control of the domains with
;; DNS-01 challenges through Cloudflare; only it holds the DNS token (a
;; secret), and the proxy only reads the certificates (as a member of the
;; acme group).
;;
;;   (service acme-service-type
;;            (acme-configuration "admin@example.org"
;;                                (list (acme-certificate "web" (list "example.org" "*.example.org")))))
;;   (service reverse-proxy-service-type
;;            (reverse-proxy-configuration
;;             (list (proxy-route "app.example.org" (unix-backend "/run/app" "http.sock"))
;;                   (proxy-route "git.example.org" (tcp-backend "127.0.0.1:3000")))))
;;
;; The Cloudflare token (Zone:DNS:Edit and Zone:Zone:Read on the zone) is
;; the secret /run/secrets/acme/cloudflare-token, sent with `ruix deploy
;; --secrets`. Both programs are in ruix-web-0.1.0 (scheme/lib/ruix-web.scm),
;; which the operating system's definitions must include.

(define web-package "ruix-web-0.1.0")
(define acme-directory "/var/lib/acme")
(define acme-certificates "/var/lib/acme/certificates")
(define acme-token "/run/secrets/acme/cloudflare-token")
(define lets-encrypt "https://acme-v02.api.letsencrypt.org/directory")
(define lets-encrypt-staging "https://acme-staging-v02.api.letsencrypt.org/directory")

;; The ACME client. Options: (acme-ca URL), Let's Encrypt by default
;; (lets-encrypt-staging is its staging CA, for trying a configuration);
;; (acme-ca-certificate FILE) to trust a test CA; (acme-resolvers
;; "IP:PORT" ...), the resolvers that must see a challenge record before
;; the CA is asked to check it (default 1.1.1.1:53); (acme-cloudflare-api
;; URL) for a stand-in API; (renew-days N), 30 by default.
(define (acme-certificate name domains) (list "acme-certificate" name domains))
(define (acme-ca url) (%option "acme-ca" url))
(define (acme-ca-certificate file) (%option "acme-ca-certificate" file))
(define (acme-resolvers . addresses) (%option "acme-resolvers" addresses))
(define (acme-cloudflare-api url) (%option "acme-cloudflare-api" url))
(define (renew-days n) (%option "renew-days" n))
(define (acme-configuration email certificates . options)
  (list "acme-configuration" email certificates (%options "acme-configuration" options)))

(define (%acme-arguments c)
  (let ((email (list-ref c 1)) (certificates (list-ref c 2)) (opts (list-ref c 3)))
    (append
     (list (file-append web-package "/bin/ruix-acme")
           "--directory" (%get opts "acme-ca" lets-encrypt) "--accept-terms"
           "--account" (string-append acme-directory "/account")
           "--certificates" acme-certificates
           "--cloudflare-token-file" acme-token
           "--renew-days" (number->string (%get opts "renew-days" 30)))
     (if (equal? email "") (list) (list "--email" email))
     (let ((ca (%get opts "acme-ca-certificate" "")))
       (if (equal? ca "") (list) (list "--ca-certificate" ca)))
     (let ((api (%get opts "acme-cloudflare-api" "")))
       (if (equal? api "") (list) (list "--cloudflare-api" api)))
     (apply append (map (lambda (r) (list "--resolver" r)) (%get opts "acme-resolvers" (list))))
     (apply append
            (map (lambda (cert)
                   (list "--certificate"
                         (string-append (list-ref cert 1) "=" (string-join (list-ref cert 2) ","))))
                 certificates)))))

(define acme-service-type
  (service-type
   "acme"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "acme" (%acme-arguments c)
                (user "acme")
                (writable-paths acme-directory)
                (secrets acme-token)
                (container (host-network) (memory-limit-mib 128) (task-limit 64))))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "acme" 961) (user-account "acme" 961 "acme" acme-directory))))
    (service-extension activation-service-type
      (lambda (c)
        (list (create-directory acme-directory 488 (owner "acme") (group "acme"))
              (create-directory acme-certificates 488 (owner "acme") (group "acme")))))
    (service-extension secret-service-type
      (lambda (c) (list (secret acme-token "acme" "acme" 256)))))
   (%refuse-extensions "acme")
   (%refuse-extensions "acme")
   (list)))

;; The reverse proxy. Backends: (unix-backend directory socket-file), the
;; directory becoming visible to the proxy's container, or (tcp-backend
;; "host:port") for a service on the machine's network. Options:
;; (proxy-listen "0.0.0.0:443" ...), (proxy-redirect "0.0.0.0:80" ...)
;; (plain HTTP redirected to HTTPS; "none" for none), (classical-key-exchange)
;; to also accept clients without post-quantum key exchange.
(define (unix-backend directory socket) (list "unix" directory socket))
(define (tcp-backend address) (list "tcp" address))
(define (proxy-route host backend) (list "proxy-route" host backend))
(define (proxy-listen . addresses) (%option "proxy-listen" addresses))
(define (proxy-redirect . addresses) (%option "proxy-redirect" addresses))
(define (classical-key-exchange) (%option "classical" 1))
(define (reverse-proxy-configuration routes . options)
  (list "reverse-proxy-configuration" routes (%options "reverse-proxy-configuration" options)))

(define (%backend-argument backend)
  (if (equal? (car backend) "unix")
      (string-append "unix:" (cadr backend) "/" (caddr backend))
      (string-append "http://" (cadr backend))))

(define (%proxy-arguments c)
  (let ((routes (list-ref c 1)) (opts (list-ref c 2)))
    (append
     (list (file-append web-package "/bin/ruix-proxy") "--certificates" acme-certificates)
     (apply append (map (lambda (a) (list "--listen" a))
                        (%get opts "proxy-listen" (list "0.0.0.0:443"))))
     (apply append (map (lambda (a) (list "--redirect-http" a))
                        (filter (lambda (a) (not (equal? a "none")))
                                (%get opts "proxy-redirect" (list "0.0.0.0:80")))))
     (if (equal? (%get opts "classical" 0) 1) (list "--classical-key-exchange") (list))
     (apply append
            (map (lambda (r)
                   (list "--route" (string-append (list-ref r 1) "=" (%backend-argument (list-ref r 2)))))
                 routes)))))

(define (%socket-directories routes)
  (map (lambda (r) (cadr (list-ref r 2)))
       (filter (lambda (r) (equal? (car (list-ref r 2)) "unix")) routes)))

(define reverse-proxy-service-type
  (service-type
   "reverse-proxy"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "reverse-proxy" (%proxy-arguments c)
                (user "ruix-proxy")
                (capabilities "net_bind_service")
                (container (host-network)
                           (apply readable-paths
                                  (cons acme-certificates (%socket-directories (list-ref c 1))))
                           (memory-limit-mib 256) (task-limit 256))))))
    (service-extension account-service-type
      (lambda (c)
        (list (user-group "ruix-proxy" 960)
              (user-account "ruix-proxy" 960 "ruix-proxy" "/var/empty"
                            (supplementary-groups "acme"))))))
   (%refuse-extensions "reverse-proxy")
   (%refuse-extensions "reverse-proxy")
   (list)))

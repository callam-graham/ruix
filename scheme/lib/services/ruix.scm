;; ruix's own services (Phase 25): the build daemon of the machine's store,
;; and a substitute server for the other machines of a homelab.
;;
;;   (service ruix-daemon-service-type
;;            (ruix-daemon-configuration
;;             (substitute-server "http://devhost.home.arpa:8080" "<devhost's public key>")
;;             (substitute-server "https://github.com/callam-graham/ruix/releases/download/substitutes-r6"
;;                                "<keys/substitutes.pub>")))
;;
;; `ruix daemon` (the service "ruix-daemon") serves the machine's store
;; /ruix to every user, building as the ruix-daemon account (uid 980) in
;; Bubblewrap sandboxes, and substitutes from the servers given, in order,
;; accepting only outputs one of their keys signed. Without servers it
;; only builds. Keys are `ruix substitute-key generate` public keys (one
;; line). It runs as root, outside the service sandbox: it owns the store.
;;
;;   (service substitute-server-service-type
;;            (substitute-server-configuration
;;             (substitute-port 8080)
;;             (substitute-interfaces "lan" "wg0")))
;;
;; The substitute server signs and publishes every output of the machine's
;; store (and its closure) into /var/lib/ruix-substitutes, every few
;; minutes (substitute-interval, seconds), with the secret key
;; /run/secrets/ruix-substitutes/secret-key (`ruix substitute-key generate
;; <name> --secret-out FILE`, sent with ruix deploy --secrets), and serves
;; that directory over HTTP (`ruix serve`): the layout ruix build
;; --substitute-urls reads.
;; HTTP is enough: every output is accepted only with a trusted signature
;; and its content hash. It runs as the ruix-substitutes account (uid
;; 127), and opens its port on the interfaces given (every interface
;; without substitute-interfaces).

(import "network.scm")

(define ruix-services-busybox "busybox-1.38.0")
(define %ruix-bubblewrap "bubblewrap-0.13.1")

;; --- The daemon.

(define (substitute-server url key)
  (list "substitute-server" (string-field "substitute URL" url) (string-field "substitute key" key)))
(define (daemon-max-silent-time seconds) (list "max-silent-time" seconds))
(define (%daemon-item i)
  (if (and (list? i) (member (car i) (list "substitute-server" "max-silent-time")))
      i
      (error "ruix-daemon-configuration: expected substitute-server or daemon-max-silent-time")))
(define (ruix-daemon-configuration . items)
  (list "ruix-daemon-configuration" (map %daemon-item items)))
(define (%daemon-servers c) (filter (lambda (i) (equal? (car i) "substitute-server")) (cadr c)))

(define (%substitutes-file c)
  (string-append
   "# Written by ruix's ruix-daemon-service-type (scheme/lib/services/ruix.scm).\n"
   "[substitutes]\n"
   (apply string-append (map (lambda (s) (string-append "url = " (list-ref s 1) "\n")) (%daemon-servers c)))
   (apply string-append (map (lambda (s) (string-append "trusted-key = " (list-ref s 2) "\n")) (%daemon-servers c)))))

(define ruix-daemon-service-type
  (service-type
   "ruix-daemon"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((silent (filter (lambda (i) (equal? (car i) "max-silent-time")) (cadr c))))
          (list (steelman-service "ruix-daemon"
                  (append (list "/sbin/ruix" "daemon" "--store" "/ruix"
                                "--bwrap" (file-append %ruix-bubblewrap "/bin/bwrap"))
                          (if (null? (%daemon-servers c)) (list) (list "--substitutes" "/etc/ruix/substitutes"))
                          (if (null? silent) (list)
                              (list "--max-silent-time" (number->string (cadr (car silent))))))
                  (user "root") (no-sandbox))))))
    (service-extension etc-service-type
      (lambda (c)
        (if (null? (%daemon-servers c))
            (list)
            (list (etc-file "/etc/ruix/substitutes" (%substitutes-file c))))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "ruix-daemon" 980) (user-account "ruix-daemon" 980 "ruix-daemon" "/var/empty")))))
   (%refuse-extensions "ruix-daemon")
   (%refuse-extensions "ruix-daemon")
   (ruix-daemon-configuration)))

;; --- The substitute server.

(define (substitute-port n) (%option "port" n))
(define (substitute-interval seconds) (%option "interval" seconds))
(define (substitute-interfaces . names) (%option "interfaces" names))
(define (substitute-server-configuration . options)
  (list "substitute-server-configuration" (%options "substitute-server-configuration" options)))

(define %substitute-dir "/var/lib/ruix-substitutes")
(define %substitute-key "/run/secrets/ruix-substitutes/secret-key")

(define (%publish-loop c)
  (let ((bb (file-append ruix-services-busybox "/bin/busybox"))
        (interval (number->string (%get (cadr c) "interval" 300))))
    (string-append
     "while :; do "
     "/sbin/ruix publish --all --secret-key " %substitute-key
     " --to " %substitute-dir " --store /ruix > /dev/null || echo 'ruix-substitutes: publishing failed' >&2; "
     bb " sleep " interval "; done")))

(define substitute-server-service-type
  (service-type
   "substitute-server"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (let ((bb (file-append ruix-services-busybox "/bin/busybox"))
              (port (number->string (%get (cadr c) "port" 8080))))
          (list (steelman-service "substitute-publish"
                  (list bb "sh" "-c" (%publish-loop c))
                  (user "ruix-substitutes") (writable-paths %substitute-dir)
                  (secrets %substitute-key))
                (steelman-service "substitute-http"
                  (list "/sbin/ruix" "serve" %substitute-dir "--listen" (string-append "0.0.0.0:" port))
                  (user "ruix-substitutes")
                  (capabilities "net_bind_service")
                  (requirement "networking"))))))
    (service-extension secret-service-type
      (lambda (c) (list (secret %substitute-key "ruix-substitutes" "ruix-substitutes" 256))))
    (service-extension activation-service-type
      (lambda (c) (list (create-directory %substitute-dir 493 (owner "ruix-substitutes") (group "ruix-substitutes")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "ruix-substitutes" 127)
                        (user-account "ruix-substitutes" 127 "ruix-substitutes" "/var/empty"))))
    (service-extension firewall-service-type
      (lambda (c)
        (let ((port (%get (cadr c) "port" 8080))
              (interfaces (%get (cadr c) "interfaces" (list))))
          (if (null? interfaces)
              (allow-tcp port)
              (apply append (map (lambda (n) (on-interface n (allow-tcp port))) interfaces)))))))
   (%refuse-extensions "substitute-server")
   (%refuse-extensions "substitute-server")
   (substitute-server-configuration)))

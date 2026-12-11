;; can-you-hear-me's server (`cyhm serve`) as a ruix service. It runs as
;; its own account, cyhm (uid and gid 950), sandboxed: it may write only
;; its state directory /var/lib/cyhm. Its API token is a secret, readable
;; only by cyhm, at /run/secrets/cyhm/token (point the configuration's
;; `token_file` there) and sent with `ruix deploy --secrets`.
;;
;;   (service cyhm-service-type "homelab-profile")
;;
;; The value is a profile package with bin/cyhm, etc/cyhm/config.toml and
;; etc/ssl/certs/ca-certificates.crt (see the ruix-homelab channel).

(define cyhm-token "/run/secrets/cyhm/token")

(define cyhm-service-type
  (service-type
   "cyhm"
   (list
    (service-extension steelman-root-service-type
      (lambda (profile)
        (list (steelman-service "cyhm"
                (list (file-append profile "/bin/cyhm")
                      "--config" (file-append profile "/etc/cyhm/config.toml") "serve")
                (user "cyhm")
                (writable-paths "/var/lib/cyhm")
                (secrets cyhm-token)
                (directory "/var/lib/cyhm")
                (environment-variables
                 (list (list "HOME" "/var/lib/cyhm")
                       (list "SSL_CERT_FILE"
                             (file-append profile "/etc/ssl/certs/ca-certificates.crt"))))))))
    (service-extension account-service-type
      (lambda (profile)
        (list (user-group "cyhm" 950) (user-account "cyhm" 950 "cyhm" "/var/lib/cyhm"))))
    (service-extension activation-service-type
      (lambda (profile) (list (create-directory "/var/lib/cyhm" 448 (owner "cyhm") (group "cyhm")))))
    (service-extension secret-service-type
      (lambda (profile) (list (secret cyhm-token "cyhm" "cyhm" 256)))))
   (%refuse-extensions "cyhm")
   (%refuse-extensions "cyhm")
   "homelab-profile"))

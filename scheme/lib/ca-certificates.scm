;; Mozilla's trusted CA certificates (Guix's nss-certs), as curl extracts
;; and publishes them, for programs verifying TLS servers: the bundle is
;; etc/ssl/certs/ca-certificates.crt. Point SSL_CERT_FILE at it (rustls,
;; OpenSSL) or link it into /etc/ssl/certs. The hash is the one curl
;; publishes beside the bundle (cacert-<date>.pem.sha256).
(import "system-x86_64.scm")

(define ca-certificates-date "2026-12-03")
(define ca-certificates-file (string-append "cacert-" ca-certificates-date ".pem"))

(define ca-certificates
  (declarations
   (source ca-certificates-file "e356a5219f234da64b8589947e3a6f1ed9fc0906358c8d354d804bf3c0ff2f12"
           (list (string-append "https://curl.se/ca/" ca-certificates-file))
           "source")
   (package (string-append "ca-certificates-" ca-certificates-date) ruix-system
     (phase-derivation-with-mounts
      "coreutils" "bin/install"
      (list (package-input "coreutils" "coreutils-9.4" "out")
            (seed-input "cacert" ca-certificates-file))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "install" (list "@input:coreutils/bin/install" "-D" "-m" "444" "cacert.pem"
                        "@output:out/etc/ssl/certs/ca-certificates.crt")
        (list) (list "coreutils" "cacert") (list "out")
        (list) (configure-options) (working-directory "@build") (list) (list)
        (list (symlink "@input:cacert" "cacert.pem"))))
      (list)))))

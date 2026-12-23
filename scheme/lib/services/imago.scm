;; imago, the photo library, as a ruix service: its own account, imago (uid
;; and gid 953), in a container without a network that may write only
;; /var/lib/imago (the database, the previews and, unless they have a place
;; of their own, the photos) and /run/imago, and reads libraries of photos
;; without being able to change them.
;;
;;   (service imago-service-type
;;            (imago-configuration
;;             (list (imago-library "Ann" "/srv/photos/Ann"))
;;             (imago-photos "/srv/imago")))
;;   (proxy-route "photos.example.org" (unix-backend "/run/imago" "http.sock"))
;;
;; A library is a directory of photos that stay where they are, with the
;; imago user whom they belong to. It may be an empty list. Each directory
;; must exist when the service starts and be readable by the account (uid
;; 953). A library whose user does not exist yet is left out, with a line in
;; the log: create the user in the web interface, then restart the service.
;; Mount other disks before the service starts, as the container does not see
;; later mounts; imago keeps what it knows of a disk that is away.
;;
;; Its secrets, sent with `ruix deploy --secrets`:
;;   imago/admin   the password of the first user, "admin"; read on the first
;;                 start only, but it must be there on every start
;;   imago/db      with (imago-database ...): that user's password
;;
;; Options:
;;   (imago-photos "/srv/imago")   where uploaded photos go, such as a larger
;;                              disk. It is made if it is not there, and
;;                              belongs to the account.
;;   (imago-database "ws://127.0.0.1:8000")   a SurrealDB server in place of
;;                              the database in /var/lib/imago: see
;;                              surrealdb.scm for how to make the user, which
;;                              is called imago, as are its namespace and
;;                              database. The container is then on the
;;                              machine's network.
;;   (imago-memory-mib n)       the container's limit, 2048 by default. What is
;;                              known of every photo is in memory; decoding a
;;                              large one takes a few hundred MiB for a moment.
;;   (imago-arguments "--trash-days" "60" ...)   see `imago-server --help`
;;
;; /sbin/imago-import copies an Immich library to imago, from a backup of
;; Immich or from a running one (imago's docs/immich.md).
;;
;; Back up /var/lib/imago and the photos together, with the service stopped.
;;
;; The operating system's definitions must include imago
;; (scheme/lib/imago.scm) and userland, and it needs the server kernel
;; (memory cgroups).

(define %imago-server "imago-0.1.0")
(define %imago-web "imago-web-0.1.0")
(define %imago-ca-certificates "ca-certificates-2026-12-03")
(define %imago-directory "/var/lib/imago")
(define %imago-socket-directory "/run/imago")
(define %imago-admin "/run/secrets/imago/admin")
(define %imago-db "/run/secrets/imago/db")

(define (imago-library user directory)
  (list "imago-library" (string-field "library user" user) (string-field "library directory" directory)))
(define (imago-photos directory) (%option "imago-photos" (string-field "photos directory" directory)))
(define (imago-database url) (%option "imago-database" (string-field "database URL" url)))
(define (imago-memory-mib n) (%option "imago-memory-mib" n))
(define (imago-arguments . arguments) (%option "imago-arguments" arguments))
(define (imago-configuration libraries . options)
  (list "imago-configuration" (list-field "libraries" libraries)
        (%options "imago-configuration" options)))

(define (%imago-libraries c) (list-ref c 1))
(define (%imago-option c name default) (%get (list-ref c 2) name default))
(define (%imago-database? c) (not (equal? (%imago-option c "imago-database" "") "")))
(define (%imago-secrets c)
  (if (%imago-database? c) (list %imago-admin %imago-db) (list %imago-admin)))
;; Where uploaded photos go, if not into its own directory.
(define (%imago-photo-directories c)
  (let ((directory (%imago-option c "imago-photos" "")))
    (if (equal? directory "") (list) (list directory))))

(define (%imago-command c)
  (append
   (list (file-append %imago-server "/bin/imago-server")
         "--listen" (string-append "unix:" %imago-socket-directory "/http.sock")
         "--data" %imago-directory
         "--web" (file-append %imago-web "/imago-web-0.1.0")
         "--admin-password-file" %imago-admin)
   (apply append (map (lambda (d) (list "--photos" d)) (%imago-photo-directories c)))
   (if (%imago-database? c)
       (list "--db" (%imago-option c "imago-database" "") "--db-password-file" %imago-db)
       (list))
   (apply append
          (map (lambda (l) (list "--library" (string-append (list-ref l 1) "=" (list-ref l 2))))
               (%imago-libraries c)))
   (%imago-option c "imago-arguments" (list))))

;; The importer, for people. It speaks TLS to the proxy; for a private
;; authority, set SSL_CERT_FILE to its certificate.
(define %imago-import-file "/etc/imago/imago-import")
(define %imago-import-text
  (string-append "#!" (file-append "dash-0.5.13.6" "/bin/dash") "\n"
                 "export SSL_CERT_FILE=\"${SSL_CERT_FILE:-"
                 (file-append %imago-ca-certificates "/etc/ssl/certs/ca-certificates.crt") "}\"\n"
                 "exec " (file-append %imago-server "/bin/imago-import") " \"$@\"\n"))

(define imago-service-type
  (service-type
   "imago"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "imago" (%imago-command c)
                (user "imago")
                (apply writable-paths
                       (append (list %imago-directory %imago-socket-directory) (%imago-photo-directories c)))
                (apply secrets (%imago-secrets c))
                (apply container
                       (append
                        (if (%imago-database? c) (list (host-network)) (list))
                        (list (apply readable-paths
                                     (map (lambda (l) (list-ref l 2)) (%imago-libraries c)))
                              (memory-limit-mib (%imago-option c "imago-memory-mib" 2048))
                              (task-limit 256))))))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "imago" 953) (user-account "imago" 953 "imago" "/var/empty"))))
    (service-extension activation-service-type
      (lambda (c)
        (append
         (map (lambda (d) (create-directory d 448 (owner "imago") (group "imago")))
              (cons %imago-directory (%imago-photo-directories c)))
         (list (create-directory %imago-socket-directory 493 (owner "imago") (group "imago"))
               (activation-link %imago-import-file "/sbin/imago-import")))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file %imago-import-file %imago-import-text 493))))
    (service-extension secret-service-type
      (lambda (c) (map (lambda (path) (secret path "imago" "imago" 256)) (%imago-secrets c)))))
   (%refuse-extensions "imago")
   (%refuse-extensions "imago")
   (imago-configuration (list))))

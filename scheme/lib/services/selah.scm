;; selah, the media server, as a ruix service: its own account, selah (uid
;; and gid 951), in a container that may write only /var/lib/selah (the
;; database and downloaded artwork) and /run/selah, and reads the media
;; libraries without being able to change them.
;;
;;   (service selah-service-type
;;            (selah-configuration
;;             (list (selah-library "movies" "/srv/media/Movies")
;;                   (selah-library "movies:Kids' Films" "/srv/media/Kids")
;;                   (selah-library "shows" "/srv/media/Shows")
;;                   (selah-library "music" "/srv/media/Music"))
;;             (selah-tmdb-key)))
;;   (proxy-route "media.example.org" (unix-backend "/run/selah" "http.sock"))
;;
;; The kinds are movies, shows, music, home_videos and audiobooks, with a
;; name of one's own after a colon. Each directory must exist when the
;; service starts, be readable by the account (uid 951) and not be inside
;; another library. Mount other disks inside a library before the service
;; starts: the container does not see later mounts, and selah keeps the items
;; of a disk that is away.
;;
;; Secrets, sent with `ruix deploy --secrets`:
;;   selah/admin   the password of the first account, "admin"; read on the
;;                 first start only, but it must be there on every start
;;   selah/tmdb    with (selah-tmdb-key): a key for The Movie Database,
;;                 without which films get no details
;; Options: (selah-tmdb-key); (selah-offline), to look nothing up, which also
;; leaves the container without a network; (selah-memory-mib n), 2048 by
;; default; (selah-arguments "--name" "Home" ...), see `selah-server --help`.
;;
;; The operating system's definitions must include selah
;; (scheme/lib/selah.scm), and it needs the server kernel (memory cgroups).

(define %selah-server "selah-0.1.0")
(define %selah-web "selah-web-0.1.0")
(define %selah-ca-certificates "ca-certificates-2026-12-03")
(define %selah-directory "/var/lib/selah")
(define %selah-socket-directory "/run/selah")
(define %selah-admin "/run/secrets/selah/admin")
(define %selah-tmdb "/run/secrets/selah/tmdb")

(define (selah-library kind directory)
  (list "selah-library" (string-field "library kind" kind) (string-field "library directory" directory)))
(define (selah-tmdb-key) (%option "selah-tmdb-key" 1))
(define (selah-offline) (%option "selah-offline" 1))
(define (selah-memory-mib n) (%option "selah-memory-mib" n))
(define (selah-arguments . arguments) (%option "selah-arguments" arguments))
(define (selah-configuration libraries . options)
  (list "selah-configuration" (list-field "libraries" libraries)
        (%options "selah-configuration" options)))

(define (%selah-libraries c) (list-ref c 1))
(define (%selah-option? c name) (equal? (%get (list-ref c 2) name 0) 1))
(define (%selah-secrets c)
  (if (%selah-option? c "selah-tmdb-key") (list %selah-admin %selah-tmdb) (list %selah-admin)))

(define (%selah-command c)
  (append
   (list (file-append %selah-server "/bin/selah-server")
         "--listen" (string-append "unix:" %selah-socket-directory "/http.sock")
         "--data" %selah-directory
         "--web" (file-append %selah-web "/selah-web-0.1.0")
         "--admin-password-file" %selah-admin)
   (if (%selah-option? c "selah-tmdb-key") (list "--tmdb-key-file" %selah-tmdb) (list))
   (if (%selah-option? c "selah-offline") (list "--offline") (list))
   (apply append
          (map (lambda (l) (list "--library" (string-append (list-ref l 1) "=" (list-ref l 2))))
               (%selah-libraries c)))
   (%get (list-ref c 2) "selah-arguments" (list))))

(define selah-service-type
  (service-type
   "selah"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "selah" (%selah-command c)
                (user "selah")
                (writable-paths %selah-directory %selah-socket-directory)
                (apply secrets (%selah-secrets c))
                (environment-variables
                 (list (list "SSL_CERT_FILE"
                             (file-append %selah-ca-certificates "/etc/ssl/certs/ca-certificates.crt"))))
                (apply container
                       (append
                        (if (%selah-option? c "selah-offline") (list) (list (host-network)))
                        (list (apply readable-paths
                                     (map (lambda (l) (list-ref l 2)) (%selah-libraries c)))
                              (memory-limit-mib (%get (list-ref c 2) "selah-memory-mib" 2048))
                              (task-limit 256))))))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "selah" 951) (user-account "selah" 951 "selah" "/var/empty"))))
    (service-extension activation-service-type
      (lambda (c)
        (list (create-directory %selah-directory 448 (owner "selah") (group "selah"))
              (create-directory %selah-socket-directory 493 (owner "selah") (group "selah")))))
    (service-extension secret-service-type
      (lambda (c) (map (lambda (path) (secret path "selah" "selah" 256)) (%selah-secrets c)))))
   (%refuse-extensions "selah")
   (%refuse-extensions "selah")
   (list)))

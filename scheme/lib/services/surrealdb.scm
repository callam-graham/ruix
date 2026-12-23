;; SurrealDB, the main database for apps written for ruix, as a service: its
;; own account, surrealdb (uid and gid 952), in a container that may write
;; only /var/lib/surrealdb, where the database is (SurrealKV; a commit is on
;; disk before it is answered).
;;
;;   (service surrealdb-service-type)
;;   (service surrealdb-service-type
;;            (surrealdb-configuration (surrealdb-memory-mib 4096)))
;;
;; It listens on 127.0.0.1:8000. SurrealDB has no Unix sockets, so it and
;; its clients are on the machine's network, (host-network): every program
;; on the machine can connect, but nobody can query without signing in
;; (guests are refused). It speaks plain HTTP and WebSocket: for clients on
;; other machines, put the reverse proxy in front, with
;; (tcp-backend "127.0.0.1:8000").
;;
;; Its secret, sent with `ruix deploy --secrets`:
;;   surrealdb/root   the password of the user "root", on one line
;; SurrealDB creates that user on the first start, when there is no root
;; user yet; changing the secret later does not change the password. To do
;; that, run DEFINE USER OVERWRITE root ON ROOT PASSWORD "..." ROLES OWNER
;; and then update the secret. The password is passed on in the
;; environment, not in an argument, which every account could read.
;;
;; Apps should not sign in as root. Give each a user of its own database:
;;   DEFINE NAMESPACE app; USE NS app; DEFINE DATABASE app; USE DB app;
;;   DEFINE USER app ON DATABASE PASSWORD "..." ROLES EDITOR;
;; and send that password as a secret of the app's own.
;;
;; Options:
;;   (surrealdb-listen "127.0.0.1:8000")   one address and port
;;   (surrealdb-memory-mib n)   the container's limit, 1024 by default and
;;                              at least 512. SurrealDB would size its
;;                              caches for the whole machine's memory, so
;;                              they are set from the limit: a quarter for
;;                              the block cache, a sixteenth for recent
;;                              writes. Above three quarters it refuses
;;                              queries, before the kernel would kill it.
;;   (surrealdb-arguments "--allow-net" "api.example.org:443" ...)
;;                              see `surreal start --help`. By default
;;                              queries cannot make outgoing connections.
;;
;; The operating system's definitions must include surrealdb
;; (scheme/lib/surrealdb.scm) and userland, and it needs the server kernel
;; (memory cgroups). People have the `surreal` command (`surreal sql`,
;; `surreal export`) as /sbin/surreal. `surreal sql` would save what is
;; typed, such as the passwords of new users, to history.txt in the current
;; directory; the command here runs it in /proc, where it cannot.

(define %surrealdb-server "surrealdb-4.0.2")
(define %surrealdb-ca-certificates "ca-certificates-2026-12-03")
(define %surrealdb-directory "/var/lib/surrealdb")
(define %surrealdb-root "/run/secrets/surrealdb/root")

(define (surrealdb-listen address)
  (%option "surrealdb-listen" (string-field "listen address" address)))
(define (surrealdb-memory-mib n)
  (if (< n 512) (error "surrealdb-memory-mib: at least 512"))
  (%option "surrealdb-memory-mib" n))
(define (surrealdb-arguments . arguments) (%option "surrealdb-arguments" arguments))
(define (surrealdb-configuration . options)
  (list "surrealdb-configuration" (%options "surrealdb-configuration" options)))

;; Reads the password (the first line, which need not end in a newline)
;; and becomes the server.
(define %surrealdb-start
  (string-append
   "IFS= read -r SURREAL_PASS < " %surrealdb-root " || [ -n \"$SURREAL_PASS\" ]"
   " || { echo '" %surrealdb-root " is empty' >&2; exit 1; }; "
   "export SURREAL_PASS; exec \"$@\""))

(define (%surrealdb-command c)
  (append
   (list (file-append "dash-0.5.13.6" "/bin/dash") "-c" %surrealdb-start "surrealdb"
         (file-append %surrealdb-server "/bin/surreal") "start"
         "--username" "root"
         "--bind" (%get (list-ref c 1) "surrealdb-listen" "127.0.0.1:8000"))
   (%get (list-ref c 1) "surrealdb-arguments" (list))
   (list (string-append "surrealkv://" %surrealdb-directory "/db"))))

;; The command for people (see above).
(define %surrealdb-command-file "/etc/surrealdb/surreal")
(define %surrealdb-command-text
  (string-append "#!" (file-append "dash-0.5.13.6" "/bin/dash") "\n"
                 "case \"$1\" in sql) cd /proc;; esac\n"
                 "exec " (file-append %surrealdb-server "/bin/surreal") " \"$@\"\n"))

(define (%surrealdb-memory c) (%get (list-ref c 1) "surrealdb-memory-mib" 1024))
;; `sixteenths` of the memory limit, in bytes (a MiB's sixteenth is 65536).
(define (%surrealdb-share c sixteenths)
  (number->string (* (%surrealdb-memory c) sixteenths 65536)))

(define surrealdb-service-type
  (service-type
   "surrealdb"
   (list
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "surrealdb" (%surrealdb-command c)
                (user "surrealdb")
                (writable-paths %surrealdb-directory)
                (secrets %surrealdb-root)
                (environment-variables
                 (list (list "SURREAL_SURREALKV_BLOCK_CACHE_CAPACITY" (%surrealdb-share c 4))
                       (list "SURREAL_SURREALKV_MAX_MEMTABLE_SIZE" (%surrealdb-share c 1))
                       (list "SURREAL_MEMORY_THRESHOLD" (%surrealdb-share c 12))
                       ;; Its HTTP client refuses to start without them.
                       (list "SSL_CERT_FILE"
                             (file-append %surrealdb-ca-certificates "/etc/ssl/certs/ca-certificates.crt"))))
                (container (host-network)
                           (memory-limit-mib (%surrealdb-memory c))
                           (task-limit 1024))))))
    (service-extension account-service-type
      (lambda (c)
        (list (user-group "surrealdb" 952)
              (user-account "surrealdb" 952 "surrealdb" "/var/empty"))))
    (service-extension activation-service-type
      (lambda (c)
        (list (create-directory %surrealdb-directory 448 (owner "surrealdb") (group "surrealdb"))
              (activation-link %surrealdb-command-file "/sbin/surreal"))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file %surrealdb-command-file %surrealdb-command-text 493))))
    (service-extension secret-service-type
      (lambda (c) (list (secret %surrealdb-root "surrealdb" "surrealdb" 256)))))
   (%refuse-extensions "surrealdb")
   (%refuse-extensions "surrealdb")
   (surrealdb-configuration)))

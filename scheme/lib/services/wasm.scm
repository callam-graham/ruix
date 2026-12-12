;; WebAssembly services (Phase 23): a WebAssembly component run by ruix-wasm
;; (Wasmtime) as its own account, in its own container, granted only what
;; its configuration lists. An HTTP component (wasi:http) is served on
;; /run/<name>/http.sock, which the reverse proxy reaches with
;; (unix-backend "/run/<name>" "http.sock"); the container then has no
;; network at all. A command component runs once, as a one-shot service.
;;
;;   (service wasm-service-type
;;            (wasm-service-configuration "hello" 980
;;              (file-append "hello-http-0.1.0" "/lib/wasm/hello_http.wasm")
;;              (wasm-environment (list (list "GREETING" "hi")))
;;              (wasm-directories (list "/var/lib/hello" "/data"))
;;              (wasm-secrets "token")))
;;
;; Grants (each also limits the container):
;;   (wasm-directories (list host guest) ...)            writable, created at activation
;;   (wasm-read-only-directories (list host guest) ...)  read-only (must exist)
;;   (wasm-secrets "file" ...)   secrets /run/secrets/<name>/<file>, owned by the
;;                               account, visible read-only at /secrets
;;   (wasm-environment (list (list "NAME" "value") ...))
;;   (wasm-connect "ip:port" ...) (wasm-listen "ip:port" ...) (wasm-name-lookup)
;;   (wasm-http-hosts "api.example.org" ...)  outgoing HTTP (wasi:http)
;;   Any network grant gives the container the machine's network.
;; Limits: (wasm-memory-mib n), per instance, 128 by default;
;; (wasm-timeout-seconds n), per request (HTTP, default 30) or run;
;; (wasm-container-memory-mib n), the whole container, 512 by default.
;; (wasm-command "arg" ...) runs a command component instead of serving HTTP.
;; The runner, ruix-wasm-0.1.0 (scheme/lib/ruix-wasm.scm), must be among the
;; operating system's definitions.

(define wasm-runner "ruix-wasm-0.1.0")

(define (wasm-directories . pairs) (%option "wasm-directories" pairs))
(define (wasm-read-only-directories . pairs) (%option "wasm-read-only-directories" pairs))
(define (wasm-secrets . files) (%option "wasm-secrets" files))
(define (wasm-environment pairs) (%option "wasm-environment" pairs))
(define (wasm-connect . addresses) (%option "wasm-connect" addresses))
(define (wasm-listen . addresses) (%option "wasm-listen" addresses))
(define (wasm-name-lookup) (%option "wasm-name-lookup" 1))
(define (wasm-http-hosts . hosts) (%option "wasm-http-hosts" hosts))
(define (wasm-memory-mib n) (%option "wasm-memory-mib" n))
(define (wasm-timeout-seconds n) (%option "wasm-timeout-seconds" n))
(define (wasm-container-memory-mib n) (%option "wasm-container-memory-mib" n))
(define (wasm-command . args) (%option "wasm-command" args))

(define (wasm-service-configuration name uid component . options)
  (list "wasm-service" (string-field "service name" name) uid (string-field "component" component)
        (%options (string-append "wasm-service-configuration " name) options)))

(define (%wasm-name c) (list-ref c 1))
(define (%wasm-opts c) (list-ref c 4))
(define (%wasm-command? c) (not (equal? (%get (%wasm-opts c) "wasm-command" #f) #f)))
(define (%wasm-socket-dir c) (string-append "/run/" (%wasm-name c)))
(define (%wasm-secret-dir c) (string-append "/run/secrets/" (%wasm-name c)))
(define (%wasm-network? c)
  (let ((o (%wasm-opts c)))
    (not (and (null? (%get o "wasm-connect" (list))) (null? (%get o "wasm-listen" (list)))
              (null? (%get o "wasm-http-hosts" (list))) (equal? (%get o "wasm-name-lookup" 0) 0)))))
(define (%flag-each flag items) (apply append (map (lambda (i) (list flag i)) items)))
(define (%grant flag pairs)
  (%flag-each flag (map (lambda (p) (string-append (car p) "::" (cadr p))) pairs)))

(define (%wasm-arguments c)
  (let* ((o (%wasm-opts c))
         (command? (%wasm-command? c))
         (secrets (%get o "wasm-secrets" (list))))
    (append
     (list (file-append wasm-runner "/bin/ruix-wasm") (if command? "run" "serve") (list-ref c 3))
     (if command? (list) (list "--unix" (string-append (%wasm-socket-dir c) "/http.sock")))
     (%grant "--dir" (%get o "wasm-directories" (list)))
     (%grant "--dir-ro" (%get o "wasm-read-only-directories" (list)))
     (if (null? secrets) (list) (list "--dir-ro" (string-append (%wasm-secret-dir c) "::/secrets")))
     (%flag-each "--env" (map (lambda (p) (string-append (car p) "=" (cadr p)))
                              (%get o "wasm-environment" (list))))
     (%flag-each "--allow-connect" (%get o "wasm-connect" (list)))
     (%flag-each "--allow-listen" (%get o "wasm-listen" (list)))
     (if (equal? (%get o "wasm-name-lookup" 0) 1) (list "--allow-name-lookup") (list))
     (%flag-each "--allow-http" (%get o "wasm-http-hosts" (list)))
     (list "--memory-mib" (number->string (%get o "wasm-memory-mib" 128)))
     (let ((t (%get o "wasm-timeout-seconds" (if command? 0 30))))
       (if (equal? t 0) (list) (list "--timeout-seconds" (number->string t))))
     (if command? (cons "--" (%get o "wasm-command" (list))) (list)))))

(define (%wasm-steelman c)
  (let* ((name (%wasm-name c)) (o (%wasm-opts c))
         (writable (map car (%get o "wasm-directories" (list))))
         (readable (map car (%get o "wasm-read-only-directories" (list))))
         (secret-files (map (lambda (f) (string-append (%wasm-secret-dir c) "/" f))
                            (%get o "wasm-secrets" (list))))
         (container-options
          (append (if (%wasm-network? c) (list (host-network)) (list))
                  (if (null? readable) (list) (list (apply readable-paths readable)))
                  (list (memory-limit-mib (%get o "wasm-container-memory-mib" 512))
                        (task-limit 128)))))
    (apply steelman-service
           (append
            (list name (%wasm-arguments c)
                  (user name)
                  (apply writable-paths
                         (if (%wasm-command? c) writable (cons (%wasm-socket-dir c) writable)))
                  (apply container container-options))
            (if (null? secret-files) (list) (list (apply secrets secret-files)))
            (if (%wasm-command? c) (list (one-shot)) (list))))))

(define wasm-service-type
  (service-type
   "wasm"
   (list
    (service-extension steelman-root-service-type (lambda (c) (list (%wasm-steelman c))))
    (service-extension account-service-type
      (lambda (c)
        (list (user-group (%wasm-name c) (list-ref c 2))
              (user-account (%wasm-name c) (list-ref c 2) (%wasm-name c) "/var/empty"))))
    (service-extension activation-service-type
      (lambda (c)
        (append
         (if (%wasm-command? c)
             (list)
             (list (create-directory (%wasm-socket-dir c) 493
                                     (owner (%wasm-name c)) (group (%wasm-name c)))))
         (map (lambda (p) (create-directory (car p) 448 (owner (%wasm-name c)) (group (%wasm-name c))))
              (%get (%wasm-opts c) "wasm-directories" (list))))))
    (service-extension secret-service-type
      (lambda (c)
        (map (lambda (f) (secret (string-append (%wasm-secret-dir c) "/" f)
                                 (%wasm-name c) (%wasm-name c) 256))
             (%get (%wasm-opts c) "wasm-secrets" (list))))))
   (%refuse-extensions "wasm")
   (%refuse-extensions "wasm")
   (list)))

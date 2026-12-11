;; The OpenSSH server as a ruix service, after Guix's openssh-service-type.
;; Post-quantum by default: the host key is a hybrid ML-DSA-44 + Ed25519
;; key (OpenSSH 10.6's ssh-mldsa44-ed25519) and key exchange is limited to
;; the hybrid ML-KEM and Streamlined NTRU Prime methods. A classical
;; Ed25519 host key is offered only with (classical-host-key), for clients
;; older than OpenSSH 10.6.
;;
;;   (service openssh-service-type
;;            (openssh-configuration "core-profile" "setgroups-shim"
;;                                   (ssh-authorized-keys "ssh-mldsa44-ed25519 AAAA... me")))
;;
;; `profile` provides bin/sh, bin/busybox, bin/ssh-keygen, sbin/sshd and
;; libexec/sshd-session; `shim` provides setgroups-shim.so (sshd runs with
;; it preloaded, see system-x86_64.scm). Other services may extend the
;; service with more authorized keys:
;;   (simple-service "my-keys" openssh-service-type (list "ssh-... key"))

(define (listen-port n) (%option "listen-port" n))
(define (ssh-authorized-keys . keys) (%option "authorized-keys" keys))
(define (classical-host-key) (%option "classical-host-key" 1))

(define (openssh-configuration profile shim . options)
  (let ((opts (%options "openssh-configuration" options)))
    (list "openssh-configuration" profile shim
          (%get opts "listen-port" 22)
          (%get opts "authorized-keys" (list))
          (%get opts "classical-host-key" 0))))

(define (%ssh-config-ref config n) (list-ref config n))

(define (%sshd-config config)
  (let ((classical (= (%ssh-config-ref config 5) 1)))
    (string-append
     "Port " (number->string (%ssh-config-ref config 3)) "\n"
     "ListenAddress 0.0.0.0\n"
     "HostKey /etc/ruix/ssh/ssh_host_mldsa44_ed25519_key\n"
     (if classical "HostKey /etc/ruix/ssh/ssh_host_ed25519_key\n" "")
     "KexAlgorithms mlkem768x25519-sha256,sntrup761x25519-sha512\n"
     "PidFile /run/sshd.pid\n"
     "AuthorizedKeysFile /etc/ruix/ssh/authorized_keys\n"
     "PermitRootLogin prohibit-password\n"
     "PasswordAuthentication no\n"
     "KbdInteractiveAuthentication no\n"
     "PubkeyAuthentication yes\n"
     "UsePAM no\n"
     "SshdSessionPath " (file-append (%ssh-config-ref config 1) "/libexec/sshd-session") "\n"
     "SshdAuthPath " (file-append (%ssh-config-ref config 1) "/libexec/sshd-auth") "\n")))

;; sshd generates its host keys on first start; they live outside the
;; store, in /etc/ruix/ssh, and survive generations.
(define (%sshd-script config)
  (let* ((profile (%ssh-config-ref config 1))
         (keygen (file-append profile "/bin/ssh-keygen"))
         (classical (= (%ssh-config-ref config 5) 1)))
    (string-append
     "D=/etc/ruix/ssh; "
     "[ -e $D/ssh_host_mldsa44_ed25519_key ] || " keygen
     " -q -t mldsa44-ed25519 -N '' -f $D/ssh_host_mldsa44_ed25519_key; "
     (if classical
         (string-append "[ -e $D/ssh_host_ed25519_key ] || " keygen
                        " -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key; ")
         "")
     "LD_PRELOAD=" (file-append (%ssh-config-ref config 2) "/setgroups-shim.so")
     " exec " (file-append profile "/sbin/sshd") " -D -e -f $D/sshd_config")))

(define openssh-service-type
  (service-type
   "openssh"
   (list
    ;; sshd must run as root to switch to the logged-in account, so it is
    ;; not sandboxed.
    (service-extension steelman-root-service-type
      (lambda (config)
        (list (steelman-service "sshd"
                (list (file-append (%ssh-config-ref config 1) "/bin/sh") "-c" (%sshd-script config))
                (user "root") (no-sandbox)))))
    (service-extension account-service-type
      (lambda (config) (list (user-group "sshd" 74) (user-account "sshd" 74 "sshd" "/var/empty"))))
    (service-extension etc-service-type
      (lambda (config)
        (list (etc-file "/etc/ruix/ssh/sshd_config" (%sshd-config config))
              (etc-file "/etc/ruix/ssh/authorized_keys"
                        (apply string-append
                               (map (lambda (k) (string-append k "\n")) (%ssh-config-ref config 4)))))))
    (service-extension activation-service-type
      (lambda (config) (list (create-directory "/var/empty" 493) (create-directory "/etc/ruix/ssh" 493))))
    (service-extension provenance-service-type
      (lambda (config)
        (list (provenance-entry "ssh-shim" (file-append (%ssh-config-ref config 2) "/setgroups-shim.so"))))))
   ;; Extensions are further authorized keys.
   (lambda (key-lists) (apply append key-lists))
   (lambda (config keys)
     (list "openssh-configuration" (%ssh-config-ref config 1) (%ssh-config-ref config 2)
           (%ssh-config-ref config 3) (append (%ssh-config-ref config 4) keys)
           (%ssh-config-ref config 5)))
   (list)))

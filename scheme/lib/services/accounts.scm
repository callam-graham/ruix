;; Programs people change their account with (Phase 28), from
;; scheme/lib/accounts.scm (add `accounts` to the operating system's
;; definitions): passwd (shadow-rs) changes one's own password, and su
;; (sudo-rs) becomes another account, given its password.
;;
;;   (service account-programs-service-type)
;;   (service account-programs-service-type (list "passwd"))    only passwd
;;
;; They are installed set-user-ID root in /run/privileged/bin (base.scm)
;; and check passwords through Linux-PAM: /etc/pam.d/passwd, su and su-l.
;; A password changed with passwd is kept across generations and boots.
(import "base.scm")

(define %account-programs
  (list (list "passwd" (file-append "shadow-rs-0.6.0" "/bin/passwd") (list "passwd"))
        (list "su" (file-append "sudo-rs-0.2.16" "/bin/su") (list "su" "su-l"))))
(define (%account-program name)
  (let ((found (filter (lambda (p) (equal? (car p) name)) %account-programs)))
    (if (null? found)
        (error (string-append "account-programs-service-type: no program " name " (passwd and su)"))
        (car found))))

;; root changes any password, and becomes anyone, without giving one.
(define (%pam-account-program)
  (let ((module (lambda (name) (file-append "linux-pam-1.7.4" (string-append "/lib/security/" name ".so")))))
    (string-append
     "# Written by ruix's account-programs-service-type.\n"
     "auth     sufficient " (module "pam_rootok") "\n"
     "auth     required " (module "pam_unix") "\n"
     "account  required " (module "pam_unix") "\n"
     "password required " (module "pam_unix") " yescrypt\n"
     "session  required " (module "pam_unix") "\n")))

(define account-programs-service-type
  (service-type
   "account-programs"
   (list
    (service-extension activation-service-type
      (lambda (names)
        (%privileged-activations
         (map (lambda (n) (let ((p (%account-program n))) (privileged-program (car p) (cadr p)))) names))))
    (service-extension etc-service-type
      (lambda (names)
        (apply append
               (map (lambda (n)
                      (map (lambda (file) (etc-file (string-append "/etc/pam.d/" file) (%pam-account-program)))
                           (caddr (%account-program n))))
                    names)))))
   (%refuse-extensions "account-programs")
   (%refuse-extensions "account-programs")
   (list "passwd" "su")))

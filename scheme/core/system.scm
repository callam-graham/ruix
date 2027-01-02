;; Operating systems and services (Phase 15), after Guix's (gnu system)
;; and (gnu services). An `operating-system` lists its fields; its
;; services are folded Guix-style: a service type names the types it
;; extends and how its value contributes to each, and a type composes
;; the contributions it receives into its own value. The fold ends at
;; the root types below, which the Rust evaluator lowers into a version
;; 2 system manifest. Packages are referred to by name: `(file-append
;; "cyhm-1.0.0" "/bin/cyhm")` becomes the output's store path.

;; References to package outputs, resolved by the evaluator.
(define (%package-name package)
  (cond ((string? package) package)
        ((and (list? package) (not (null? package)) (equal? (car package) "package"))
         (cadr package))
        (else (error "expected a package or a package name"))))
(define (package-output package output)
  (string-append "@{" (%package-name package) ":" (string-field "output" output) "}"))
(define (file-append package path)
  (string-append (package-output package "out") (string-field "path" path)))

;; Options of the records with optional fields: `(user "cyhm")`.
(define (%option key value) (list "option" key value))
(define (%options who items)
  (map (lambda (item)
         (if (and (list? item) (not (null? item)) (equal? (car item) "option"))
             item
             (error (string-append who ": expected options such as (user \"name\")"))))
       items))
(define (%get options key default)
  (let ((found (filter (lambda (o) (equal? (cadr o) key)) options)))
    (if (null? found) default (caddr (car found)))))
(define (user name) (%option "user" (string-field "user" name)))
(define (group name) (%option "group" (string-field "group" name)))
(define (requirement . services) (%option "requirement" services))
(define (environment-variables pairs) (%option "environment" (list-field "environment variables" pairs)))
(define (writable-paths . paths) (%option "writable" paths))
(define (capabilities . names) (%option "capabilities" names))
(define (secrets . paths) (%option "secrets" paths))
(define (directory path) (%option "directory" (string-field "directory" path)))
(define (respawn-limit n) (%option "respawn-limit" n))
(define (actions . named) (%option "actions" named))
(define (no-sandbox) (%option "isolated" 0))
(define (one-shot) (%option "one-shot" 1))
(define (stop-command . argv) (%option "stop-command" argv))
(define (check-with program) (%option "check" (string-field "check program" program)))
(define (shell path) (%option "shell" (string-field "shell" path)))
(define (supplementary-groups . names) (%option "supplementary-groups" names))
;; An account's initial password, as a crypt(3) hash (`mkpasswd`, or
;; `openssl passwd -6`): it is in the store, readable by every user, so
;; change it with `passwd` after the first login; that one is kept.
(define (password hash) (%option "password" (string-field "password" hash)))
(define (mount-options . options) (%option "mount-options" options))
(define (create-mount-point) (%option "create-mount-point" 1))
(define (owner name) (%option "owner" (string-field "owner" name)))

;; Containers (Phase 22): `(container option ...)` in a steelman-service
;; runs it with its own namespaces, a root holding only its store closure
;; and declared paths, cgroup limits and a system call filter. Options:
;;   (host-network)                  the machine's network (default: only
;;                                   loopback, reached through Unix sockets)
;;   (readable-paths "/run/app" ...) machine paths visible read-only
;;   (memory-limit-mib 256) (task-limit 64) (cpu-weight 100)
;;   (allowed-system-calls "clock_adjtime" ...)  calls the filter refuses
;;                                   by default that the service needs
(define (host-network) (%option "network" "host"))
(define (readable-paths . paths) (%option "readable" paths))
(define (memory-limit-mib n) (%option "memory-mib" n))
(define (task-limit n) (%option "tasks" n))
(define (cpu-weight n) (%option "cpu-weight" n))
(define (allowed-system-calls . names) (%option "system-calls" names))
(define (container . options)
  (let ((opts (%options "container" options)))
    (%option "container"
             (list "container" (%get opts "network" "none") (%get opts "readable" (list))
                   (%get opts "memory-mib" 0) (%get opts "tasks" 0) (%get opts "cpu-weight" 0)
                   (%get opts "system-calls" (list))))))

;; Records the root types collect.
;; A supervised process. It runs as its `user` (required: a service runs
;; as root only by saying `(user "root")`), with the user's primary group
;; unless `(group ...)`, in a sandbox unless `(no-sandbox)`; see the
;; manifest's `ServiceSpec`.
(define (steelman-service name command . options)
  (let* ((opts (%options (string-append "steelman-service " name) options))
         (account (%get opts "user" "")))
    (if (equal? account "")
        (error (string-append "steelman-service " name
                              ": no (user ...); a service runs as root only with (user \"root\")"))
        (list "steelman-service" (string-field "service name" name)
              (list-field "command" command)
              account
              (%get opts "group" "")
              (%get opts "requirement" (list))
              (%get opts "environment" (list))
              (%get opts "writable" (list))
              (%get opts "capabilities" (list))
              (%get opts "secrets" (list))
              (%get opts "directory" "")
              (%get opts "respawn-limit" 3)
              (%get opts "actions" (list))
              (%get opts "isolated" 1)
              (%get opts "one-shot" 0)
              (%get opts "stop-command" (list))
              (%get opts "container" (list))))))
(define (service-action name . argv) (list (string-field "action name" name) argv))
(define (user-account name uid group home . options)
  (let ((opts (%options (string-append "user-account " name) options)))
    (list "user-account" (string-field "account name" name) uid (string-field "group" group)
          (string-field "home directory" home)
          (%get opts "shell" "/bin/false")
          (%get opts "supplementary-groups" (list))
          (%get opts "password" ""))))
(define (user-group name gid) (list "user-group" (string-field "group name" name) gid))
;; `mode` is optional: 420 (0644) by default, 493 (0755) for scripts.
(define (etc-file path text . mode)
  (list "etc-file" (string-field "etc file" path) (string-field "etc file text" text)
        (if (null? mode) 420 (car mode))))
(define (create-directory path mode . options)
  (let ((opts (%options (string-append "create-directory " path) options)))
    (list "create-directory" (string-field "directory" path) mode
          (%get opts "owner" "") (%get opts "group" ""))))
(define (activation-link source target)
  (list "activation-link" (string-field "link source" source) (string-field "link target" target)))
(define (activation-program name argv)
  (list "activation-program" (string-field "activation name" name) (list-field "argv" argv)))
;; Copy a file, replacing the target in one step: `mode` is an integer,
;; and options are (owner name), (group name) and (if-missing), which
;; leaves a target that exists and is not empty alone.
(define (if-missing) (%option "if-missing" 1))
(define (activation-copy source target mode . options)
  (let ((opts (%options (string-append "activation-copy " target) options)))
    (list "activation-copy" (string-field "copy source" source) (string-field "copy target" target) mode
          (%get opts "owner" "") (%get opts "group" "") (%get opts "if-missing" 0))))
;; Write `value` to a file under /proc/sys/ or /sys/.
(define (kernel-setting path value)
  (list "kernel-setting" (string-field "kernel setting" path) (string-field "kernel setting value" value)))
;; A secret: its path under /run/secrets, owner, group and mode. Its
;; contents come from `ruix deploy --secrets`, never from the store.
(define (secret path owner group mode)
  (list "secret" (string-field "secret path" path) (string-field "secret owner" owner)
        (string-field "secret group" group) mode))
(define (provenance-entry key value)
  (list "provenance" (string-field "provenance key" key) (string-field "provenance value" value)))
(define (file-system mount-point device type . options)
  (let ((opts (%options (string-append "file-system " mount-point) options)))
    (list "file-system" (string-field "mount point" mount-point) (string-field "device" device)
          (string-field "file system type" type)
          (%get opts "mount-options" (list))
          (%get opts "create-mount-point" 0)
          (%get opts "check" ""))))
;; Syslinux boots the image on BIOS machines; with a GRUB package for UEFI
;; (grub-efi-2.14, scheme/lib/grub.scm), the same image also boots on UEFI
;; machines.
(define (syslinux-bootloader image-tools . uefi)
  (if (null? uefi)
      (list "syslinux" (%package-name image-tools))
      (list "syslinux" (%package-name image-tools) (%package-name (car uefi)))))

;; Service types and services.
(define (service-extension target compute) (list "service-extension" target compute))
(define (service-type name extensions compose extend default-value)
  (list "service-type" (string-field "service type name" name) (list-field "extensions" extensions)
        compose extend default-value))
(define (service type . value)
  (list "service" type (if (null? value) (list-ref type 5) (car value))))
(define (%refuse-extensions name)
  (lambda (values) (error (string-append "service type " name " cannot be extended"))))
;; A service of a new type that only extends `target` with `value`.
(define (simple-service name target value)
  (service (service-type name (list (service-extension target (lambda (v) v)))
                         (%refuse-extensions name) (%refuse-extensions name) value)))

;; The root types: their values are lists of records, and they compose
;; contributions by concatenation.
(define (%concatenate lists) (apply append lists))
(define (%root-type name)
  (service-type name (list) %concatenate (lambda (value extra) (append value extra)) (list)))
(define steelman-root-service-type (%root-type "steelman-root"))
(define account-service-type (%root-type "account"))
(define etc-service-type (%root-type "etc"))
(define activation-service-type (%root-type "activation"))
(define secret-service-type (%root-type "secret"))
(define provenance-service-type (%root-type "provenance"))
;; The system log steelman keeps: a list of one (list size-in-bytes old-logs)
;; at most (syslog-service-type, scheme/lib/services/base.scm).
(define system-log-service-type (%root-type "system-log"))

;; The fold.
(define (%type-name type) (cadr type))
(define (%service-type s) (cadr s))
(define (%extensions-to target s)
  (filter (lambda (e) (equal? (%type-name (cadr e)) target)) (caddr (%service-type s))))
(define (%contributions target services)
  (%concatenate
   (map (lambda (s)
          (map (lambda (e) ((caddr e) (%final-value s services))) (%extensions-to target s)))
        services)))
;; A service's value extended by every service extending its type.
(define (%final-value s services)
  (let* ((type (%service-type s))
         (extra (%contributions (%type-name type) services)))
    (if (null? extra)
        (caddr s)
        ((list-ref type 4) (caddr s) ((list-ref type 3) extra)))))
(define (%root-value type services)
  (%concatenate (%contributions (%type-name type) services)))

;; operating-system fields.
(define (%field name value) (list "os-field" name value))
(define (host-name name) (%field "host-name" (string-field "host name" name)))
(define (timezone zone) (%field "timezone" (string-field "timezone" zone)))
(define (locale name) (%field "locale" (string-field "locale" name)))
(define (kernel package) (%field "kernel" (%package-name package)))
(define (kernel-arguments arguments) (%field "kernel-arguments" (list-field "kernel arguments" arguments)))
;; CPU microcode packages (scheme/lib/microcode.scm), loaded by the kernel
;; at the very start of boot; it picks the running CPU's.
(define (microcode items) (%field "microcode" (map %package-name (list-field "microcode" items))))
(define (initrd busybox) (%field "initrd" (%package-name busybox)))
(define (bootloader configuration) (%field "bootloader" configuration))
(define (file-systems items) (%field "file-systems" (list-field "file systems" items)))
(define (swap-devices items) (%field "swap-devices" (list-field "swap devices" items)))
(define (users items) (%field "users" (list-field "users" items)))
(define (groups items) (%field "groups" (list-field "groups" items)))
(define (packages items) (%field "packages" (map %package-name (list-field "packages" items))))
(define (services items) (%field "services" (list-field "services" items)))
(define (definitions . declarations) (%field "definitions" declarations))
;; Substitute servers and their trusted keys (/etc/ruix/substitutes), and
;; the keys deployments may be signed with (/etc/ruix/authorized-keys).
(define (substitutes urls keys)
  (%field "substitutes" (list (list-field "substitute urls" urls) (list-field "trusted keys" keys))))
(define (authorized-keys keys) (%field "authorized-keys" (list-field "authorized keys" keys)))
;; Rotate each service's log at `size` bytes, keeping `keep` old logs
;; (default 1 MiB and 3).
(define (service-log-rotation size keep) (%field "log-rotation" (list size keep)))

(define (%os-get fields name default)
  (let ((found (filter (lambda (f) (equal? (cadr f) name)) fields)))
    (if (null? found) default (caddr (car found)))))
(define (%lines items) (apply string-append (map (lambda (i) (string-append i "\n")) items)))
;; Services every system has (Guix's essential services): /etc files
;; from the operating-system's fields.
(define (%essential-services fields)
  (let* ((host (%os-get fields "host-name" ""))
         (zone (%os-get fields "timezone" "UTC"))
         (subs (%os-get fields "substitutes" (list)))
         (keys (%os-get fields "authorized-keys" (list)))
         (files (append
                 (list (etc-file "/etc/hostname" (string-append host "\n"))
                       (etc-file "/etc/hosts" (string-append "127.0.0.1 localhost " host "\n::1 localhost\n"))
                       (etc-file "/etc/timezone" (string-append zone "\n")))
                 (if (null? subs)
                     (list)
                     (list (etc-file "/etc/ruix/substitutes"
                                     (string-append "[substitutes]\n"
                                                    (%lines (map (lambda (u) (string-append "url = " u)) (car subs)))
                                                    (%lines (map (lambda (k) (string-append "trusted-key = " k)) (cadr subs)))))))
                 (if (null? keys)
                     (list)
                     (list (etc-file "/etc/ruix/authorized-keys" (%lines keys)))))))
    (list (simple-service "essential-etc" etc-service-type files))))

(define (operating-system . fields)
  (let* ((fields (map (lambda (f)
                        (if (and (list? f) (not (null? f)) (equal? (car f) "os-field"))
                            f
                            (error "operating-system: expected fields such as (host-name \"x\")")))
                      fields))
         (all (append (%os-get fields "services" (list)) (%essential-services fields))))
    (if (equal? (%os-get fields "host-name" "") "")
        (error "operating-system: (host-name ...) is required")
        (list "operating-system"
              (list "host-name" (%os-get fields "host-name" ""))
              (list "timezone" (%os-get fields "timezone" "UTC"))
              (list "locale" (%os-get fields "locale" "C.UTF-8"))
              (list "kernel" (%os-get fields "kernel" ""))
              (list "kernel-arguments" (%os-get fields "kernel-arguments" (list)))
              (list "microcode" (%os-get fields "microcode" (list)))
              (list "initrd" (%os-get fields "initrd" ""))
              (list "bootloader" (%os-get fields "bootloader" (list)))
              (list "file-systems" (%os-get fields "file-systems" (list)))
              (list "swap-devices" (%os-get fields "swap-devices" (list)))
              (list "log-rotation" (%os-get fields "log-rotation" (list)))
              (list "packages" (%os-get fields "packages" (list)))
              (list "definitions" (%os-get fields "definitions" (list)))
              (list "accounts" (append (%os-get fields "groups" (list))
                                       (%os-get fields "users" (list))
                                       (%root-value account-service-type all)))
              (list "etc" (%root-value etc-service-type all))
              (list "activation" (%root-value activation-service-type all))
              (list "services" (%root-value steelman-root-service-type all))
              (list "system-log" (%root-value system-log-service-type all))
              (list "secrets" (%root-value secret-service-type all))
              (list "provenance" (%root-value provenance-service-type all))))))

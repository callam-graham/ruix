;; The graphical desktop's services (Phase 27): seatd, which gives the
;; session the display and input devices without logind, and greetd, which
;; logs people in on a virtual terminal (with agreety, its text greeter)
;; and starts their session: niri by default. Packages: scheme/lib/session.scm.
;;
;;   (service seatd-service-type)
;;   (service greetd-service-type
;;            (greetd-configuration (greetd-users "alice")))
;;
;; People who log in need the "seat" group (seatd's socket) and a password
;; (user-account's `(password ...)`, or `passwd`):
;;   (user-account "alice" 1000 "users" "/home/alice" (shell ...)
;;                 (supplementary-groups "seat") (password "$6$..."))
;;
;; D-Bus: dbus-service-type runs the system bus; every session runs in a
;; session bus of its own (dbus-run-session). PipeWire (sound, and screens
;; for screen sharing) runs in the session with (session-pipewire): people
;; using it need the "audio" group, and the sound cards' device files that
;; group (kernel-modules-service-type's `(device-group "snd" "audio")`).
;;
;; greetd-configuration options:
;;   (greetd-users "alice" ...)   who gets a runtime directory
;;                                (/run/user/<name>, XDG_RUNTIME_DIR)
;;   (greetd-session "command")   the session command (default: niri, with
;;                                (niri-config ...) if given)
;;   (niri-config "text")         niri's configuration (/etc/niri/config.kdl);
;;                                without it, niri's default, written to
;;                                ~/.config/niri/config.kdl on first start
;;   (greetd-vt 1)                the virtual terminal (default 1)
;;   (niri-software-rendering)    let niri render with Mesa's software
;;                                renderer (virtual machines without 3D)
;;   (session-pipewire)           start PipeWire, its PulseAudio server and
;;                                WirePlumber with the session
;;
;; The session runs `/etc/greetd/session`: it sets XDG_RUNTIME_DIR,
;; XDG_SESSION_TYPE=wayland, LIBSEAT_BACKEND=seatd, LANG (C.UTF-8 unless
;; set; LOCPATH names glibc-locales-2.44's C.UTF-8 and en_US.UTF-8),
;; XCURSOR_PATH and XCURSOR_THEME (the profile's Adwaita) and PATH (privileged programs,
;; then the system profile), starts a session bus and runs the command
;; (and PipeWire), errors going to $XDG_RUNTIME_DIR/session.log. It uses only the shell's builtins (the
;; system profile need not have `id`). greetd authenticates through
;; PAM (/etc/pam.d/greetd: pam_unix).

(define %seatd "seatd-0.9.3")
(define %greetd "greetd-0.10.3")
(define %linux-pam "linux-pam-1.7.4")
(define %niri "niri-26.04")
(define %dbus "dbus-1.16.6")
(define %pipewire "pipewire-1.6.12")
(define %wireplumber "wireplumber-0.5.21")

;; D-Bus's machine ID, which its buses need (/var/lib/dbus/machine-id).
(define (%dbus-machine-id)
  (list (create-directory "/var/lib/dbus" 493)
        (activation-program "dbus-machine-id"
          (list (file-append %dbus "/bin/dbus-uuidgen") "--ensure=/var/lib/dbus/machine-id"))))

;; The system bus's configuration: D-Bus's own, and policies services put
;; in /etc/dbus-1/system.d.
(define (%dbus-system-conf)
  (string-append
   "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN\"\n"
   " \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n"
   "<busconfig>\n"
   "  <include>" (file-append %dbus "/share/dbus-1/system.conf") "</include>\n"
   "  <includedir>/etc/dbus-1/system.d</includedir>\n"
   "</busconfig>\n"))

(define dbus-service-type
  (service-type
   "dbus"
   (list
    ;; dbus-daemon opens its socket as root and then runs as messagebus.
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "dbus"
                ;; Not --system, which names D-Bus's own file: the one in /etc
                ;; includes it (and its <type>system</type>).
                (list (file-append %dbus "/bin/dbus-daemon") "--nofork" "--nopidfile"
                      "--config-file=/etc/dbus-1/system.conf")
                (user "root") (no-sandbox)))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "messagebus" 131)
                        (user-account "messagebus" 131 "messagebus" "/var/empty"))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file "/etc/dbus-1/system.conf" (%dbus-system-conf)))))
    (service-extension activation-service-type
      (lambda (c) (append (list (create-directory "/var/empty" 493)
                                (create-directory "/run/dbus" 493))
                          (%dbus-machine-id)))))
   (%refuse-extensions "dbus")
   (%refuse-extensions "dbus")
   (list)))

(define seatd-service-type
  (service-type
   "seatd"
   (list
    ;; seatd opens DRM and input devices and switches virtual terminals
    ;; for the session, so it runs as root, unsandboxed.
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "seatd" (list (file-append %seatd "/bin/seatd") "-g" "seat")
                (user "root") (no-sandbox)))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "seat" 129)))))
   (%refuse-extensions "seatd")
   (%refuse-extensions "seatd")
   (list)))

(define (greetd-users . names) (%option "greetd-users" names))
(define (greetd-session command) (%option "greetd-session" (string-field "session command" command)))
(define (niri-config text) (%option "niri-config" (string-field "niri configuration" text)))
(define (greetd-vt n) (%option "greetd-vt" n))
(define (niri-software-rendering) (%option "niri-software-rendering" 1))
(define (session-pipewire) (%option "session-pipewire" 1))
(define (greetd-configuration . options)
  (list "greetd-configuration" (%options "greetd-configuration" options)))

(define (%greetd-get c key default) (%get (cadr c) key default))
(define (%greetd-command c)
  (%greetd-get c "greetd-session"
               (string-append (file-append %niri "/bin/niri")
                              (if (equal? (%greetd-get c "niri-config" "") "")
                                  ""
                                  " --config /etc/niri/config.kdl"))))

(define (%greetd-session-script c)
  (let ((pipewire (equal? (%greetd-get c "session-pipewire" 0) 1)))
    (string-append
     "#!/bin/sh\n"
     "# The desktop session, started by greetd as the person logged in.\n"
     "XDG_RUNTIME_DIR=\"/run/user/$USER\"\n"
     "if [ ! -d \"$XDG_RUNTIME_DIR\" ] || [ ! -O \"$XDG_RUNTIME_DIR\" ]; then\n"
     "  echo \"session: $XDG_RUNTIME_DIR is missing or not yours (greetd-users)\" >&2\n"
     "  exit 1\n"
     "fi\n"
     "export XDG_RUNTIME_DIR\n"
     "export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=niri XDG_SESSION_DESKTOP=niri\n"
     "export LIBSEAT_BACKEND=seatd\n"
     ;; A UTF-8 locale (foot needs one), from glibc-locales-2.44.
     "export LOCPATH=" (file-append "glibc-locales-2.44" "/lib/locale") "\n"
     "export LANG=\"${LANG:-C.UTF-8}\"\n"
     "export XCURSOR_PATH=\"$HOME/.local/share/icons:/ruix/current/profile/share/icons\"\n"
     "export XCURSOR_THEME=\"${XCURSOR_THEME:-Adwaita}\"\n"
     (if (equal? (%greetd-get c "niri-software-rendering" 0) 1)
         "export NIRI_ALLOW_SOFTWARE_RENDERING=1\n"
         "")
     "export PATH=\"/run/privileged/bin:/ruix/current/profile/bin:$PATH\"\n"
     "log=\"$XDG_RUNTIME_DIR/session.log\"\n"
     ;; The rest runs again inside a session bus of its own.
     "if [ -z \"${DBUS_SESSION_BUS_ADDRESS:-}\" ]; then\n"
     "  exec " (file-append %dbus "/bin/dbus-run-session")
     " --dbus-daemon=" (file-append %dbus "/bin/dbus-daemon") " -- \"$0\" 2>>\"$log\"\n"
     "fi\n"
     (if pipewire
         (string-append
          (file-append %pipewire "/bin/pipewire") " 2>>\"$log\" &\n"
          "pids=$!\n"
          ;; WirePlumber and the PulseAudio server connect to PipeWire.
          "i=0\n"
          "while [ ! -S \"$XDG_RUNTIME_DIR/pipewire-0\" ] && [ $i -lt 10 ]; do sleep 1; i=$((i + 1)); done\n"
          (file-append %wireplumber "/bin/wireplumber") " 2>>\"$log\" &\n"
          "pids=\"$pids $!\"\n"
          (file-append %pipewire "/bin/pipewire") " -c pipewire-pulse.conf 2>>\"$log\" &\n"
          "pids=\"$pids $!\"\n"
          (%greetd-command c) " 2>>\"$log\"\n"
          "status=$?\n"
          "kill $pids 2>/dev/null\n"
          "exit $status\n")
         (string-append "exec " (%greetd-command c) " 2>>\"$log\"\n")))))

(define (%greetd-config c)
  (string-append
   "[terminal]\n"
   "vt = " (number->string (%greetd-get c "greetd-vt" 1)) "\n\n"
   "[default_session]\n"
   "command = \"" (file-append %greetd "/bin/agreety") " --cmd /etc/greetd/session\"\n"
   "user = \"greeter\"\n"))

(define (%pam-greetd)
  (let ((unix (file-append %linux-pam "/lib/security/pam_unix.so")))
    (string-append
     "# greetd's logins (greetd-service-type).\n"
     "auth     required " unix "\n"
     "account  required " unix "\n"
     "password required " unix " yescrypt\n"
     "session  required " unix "\n")))

(define greetd-service-type
  (service-type
   "greetd"
   (list
    ;; greetd authenticates people and starts their sessions as them, so it
    ;; runs as root, unsandboxed.
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "greetd" (list (file-append %greetd "/bin/greetd"))
                (user "root") (no-sandbox) (requirement "seatd")))))
    (service-extension account-service-type
      (lambda (c) (list (user-group "greeter" 130)
                        (user-account "greeter" 130 "greeter" "/var/empty"
                                      (supplementary-groups "seat")))))
    (service-extension etc-service-type
      (lambda (c)
        (append
         (list (etc-file "/etc/greetd/config.toml" (%greetd-config c))
               (etc-file "/etc/greetd/session" (%greetd-session-script c) 493)
               (etc-file "/etc/pam.d/greetd" (%pam-greetd)))
         (if (equal? (%greetd-get c "niri-config" "") "")
             (list)
             (list (etc-file "/etc/niri/config.kdl" (%greetd-get c "niri-config" "")))))))
    (service-extension activation-service-type
      (lambda (c)
        (append
         (list (create-directory "/var/empty" 493) (create-directory "/run/user" 493))
         (%dbus-machine-id)
         (map (lambda (name)
                (create-directory (string-append "/run/user/" name) 448 (owner name)))
              (%greetd-get c "greetd-users" (list)))))))
   (%refuse-extensions "greetd")
   (%refuse-extensions "greetd")
   (greetd-configuration)))

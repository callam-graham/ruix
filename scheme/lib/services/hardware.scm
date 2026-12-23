;; Kernel modules and firmware (Phase 25).
;;
;; A desktop runs the desktop kernel (linux-6.12.121-desktop,
;; scheme/lib/linux-desktop.scm), whose drivers for graphics, Wi-Fi,
;; Bluetooth, sound and so on are loadable modules:
;;
;;   (service kernel-modules-service-type
;;            (kernel-modules-configuration "linux-6.12.121-desktop"
;;              (kernel-firmware "linux-firmware-desktop-20261124")
;;              (load-modules "uvcvideo")))
;;
;; /lib/modules points at the kernel's modules (read-only, in the store),
;; through /run/ruix/modules, which the system profile's lib/modules names
;; (desktop-profile has it; /lib is the profile's lib),
;; /sbin/modprobe is ruix-devices (crates/devices, in ruix-base-0.1.0; the
;; kernel runs it for modules it asks for itself), and the kernel loads firmware from the firmware package. The service
;; "kernel-modules" loads the module of every device present at boot (by
;; its modalias), then those listed in
;; load-modules, and keeps running to load the modules of devices plugged
;; in later (kernel uevents). It runs as root with only CAP_SYS_MODULE.
;; The kernel argument and the operating-system's kernel must name the
;; same kernel.
;;
;; Without udev, device files belong to root. `(device-group "snd" "audio")`
;; gives the files under /dev/snd (sound cards) to the group audio, read
;; and write (0660): those present once the boot's modules are loaded, and
;; those added later. The group must be declared (operating-system's
;; groups), and the service then also has CAP_CHOWN and CAP_FOWNER and a
;; writable /dev.
;;
;; A server runs the server kernel, whose drivers are built in, and can
;; refuse every module from then on (kernel.modules_disabled, which only
;; a reboot clears):
;;
;;   (service kernel-module-lock-service-type)
;;
;; Firmware for built-in drivers (a server's network adapter, say) is set
;; the same way, without modules:
;;
;;   (service kernel-firmware-service-type "linux-firmware-net-20261124")


(define (kernel-firmware package) (%option "firmware" (%package-name package)))
(define (load-modules . names) (%option "load" names))
(define (device-group directory group)
  (%option "device-group" (list (string-field "device directory" directory)
                                (string-field "device group" group))))
(define (kernel-modules-configuration kernel . options)
  (list "kernel-modules-configuration" (%package-name kernel)
        (%options "kernel-modules-configuration" options)))

(define (%firmware-activation package)
  (list (kernel-setting "/sys/module/firmware_class/parameters/path" (file-append package "/lib/firmware"))))

(define (%device-groups c)
  (map caddr (filter (lambda (o) (equal? (cadr o) "device-group")) (list-ref c 2))))

(define kernel-modules-service-type
  (service-type
   "kernel-modules"
   (list
    (service-extension activation-service-type
      (lambda (c)
        (let ((firmware (%get (list-ref c 2) "firmware" "")))
          (append
           ;; /lib is the system profile's lib (in the store): the profile
           ;; links lib/modules to /run/ruix/modules (desktop-profile does).
           (list (activation-link (file-append (list-ref c 1) "/lib/modules") "/run/ruix/modules")
                 ;; The kernel loads modules it needs itself (a sound card's
                 ;; codec drivers, file systems, crypto) by running
                 ;; /sbin/modprobe.
                 (activation-link (file-append "ruix-base-0.1.0" "/bin/modprobe") "/sbin/modprobe"))
           (if (equal? firmware "") (list) (%firmware-activation firmware))))))
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "kernel-modules"
                (append (list (file-append "ruix-base-0.1.0" "/bin/ruix-devices") "run")
                        (apply append (map (lambda (m) (list "--load" m)) (%get (list-ref c 2) "load" (list))))
                        (apply append (map (lambda (g) (list "--group" (car g) (cadr g))) (%device-groups c))))
                (user "root")
                (if (null? (%device-groups c))
                    (capabilities "sys_module")
                    (capabilities "sys_module" "chown" "fowner"))
                ;; A device file's group and mode change only on a
                ;; writable mount of /dev.
                (apply writable-paths (if (null? (%device-groups c)) (list) (list "/dev"))))))))
   (%refuse-extensions "kernel-modules")
   (%refuse-extensions "kernel-modules")
   (list)))

(define kernel-module-lock-service-type
  (service-type
   "kernel-module-lock"
   (list
    (service-extension activation-service-type
      (lambda (c)
        (list (kernel-setting "/proc/sys/kernel/modules_disabled" "1")))))
   (%refuse-extensions "kernel-module-lock")
   (%refuse-extensions "kernel-module-lock")
   (list)))

(define kernel-firmware-service-type
  (service-type
   "kernel-firmware"
   (list
    (service-extension activation-service-type
      (lambda (package) (%firmware-activation (%package-name package)))))
   (%refuse-extensions "kernel-firmware")
   (%refuse-extensions "kernel-firmware")
   (list)))

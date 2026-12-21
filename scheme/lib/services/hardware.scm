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
;; /sbin/modprobe is BusyBox's (the kernel runs it for modules it asks for
;; itself), and the kernel loads firmware from the firmware package. The service
;; "kernel-modules" loads the module of every device present at boot (by
;; its modalias, with BusyBox's modprobe), then those listed in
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

(define hardware-busybox "busybox-1.38.0")

(define (kernel-firmware package) (%option "firmware" (%package-name package)))
(define (load-modules . names) (%option "load" names))
(define (device-group directory group)
  (%option "device-group" (list (string-field "device directory" directory)
                                (string-field "device group" group))))
(define (kernel-modules-configuration kernel . options)
  (list "kernel-modules-configuration" (%package-name kernel)
        (%options "kernel-modules-configuration" options)))

(define (%firmware-activation package)
  (list (activation-program "kernel-firmware"
          (list (file-append hardware-busybox "/bin/busybox") "sh" "-c"
                (string-append "printf %s " (file-append package "/lib/firmware")
                               " > /sys/module/firmware_class/parameters/path")))))

;; The uevent handler: load the module of a device being added.
(define (%device-groups c)
  (map caddr (filter (lambda (o) (equal? (cadr o) "device-group")) (list-ref c 2))))
(define (%hotplug-script c)
  (let ((bb (file-append hardware-busybox "/bin/busybox")))
    (string-append
     "#!" bb " sh\n"
     "# Written by ruix's kernel-modules-service-type: loads the modules of\n"
     "# devices the kernel reports (BusyBox's uevent sets ACTION, MODALIAS and\n"
     "# DEVNAME), and gives device files to their groups (device-group).\n"
     (apply string-append
            (map (lambda (g)
                   (string-append
                    "case \"$ACTION:$DEVNAME\" in add:" (car g) "/*) "
                    bb " chgrp " (cadr g) " \"/dev/$DEVNAME\" && " bb " chmod 660 \"/dev/$DEVNAME\" ;; esac\n"))
                 (%device-groups c)))
     "[ \"$ACTION\" = add ] && [ -n \"$MODALIAS\" ] && exec " bb " modprobe -q \"$MODALIAS\"\n"
     "exit 0\n")))

(define (%modules-start c)
  (let ((bb (file-append hardware-busybox "/bin/busybox"))
        (extra (%get (list-ref c 2) "load" (list))))
    (string-append
     ;; Coldplug: every device's modalias, each module once.
     bb " find /sys/devices -name modalias -type f | " bb " xargs " bb " cat 2>/dev/null"
     " | " bb " sort -u | " bb " xargs -n 1 " bb " modprobe -q 2>/dev/null; "
     (if (null? extra)
         ""
         (string-append bb " modprobe -a " (string-join extra " ") "; "))
     ;; Device files made while the modules loaded.
     (apply string-append
            (map (lambda (g)
                   (string-append bb " find /dev/" (car g) " -type c -exec " bb " chgrp " (cadr g)
                                  " {} + -exec " bb " chmod 660 {} + 2>/dev/null; "))
                 (%device-groups c)))
     "exec " bb " uevent /etc/ruix/hotplug")))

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
                 (activation-link (file-append hardware-busybox "/bin/busybox") "/sbin/modprobe"))
           (if (equal? firmware "") (list) (%firmware-activation firmware))))))
    (service-extension etc-service-type
      (lambda (c) (list (etc-file "/etc/ruix/hotplug" (%hotplug-script c) 493))))
    (service-extension steelman-root-service-type
      (lambda (c)
        (list (steelman-service "kernel-modules"
                (list (file-append hardware-busybox "/bin/busybox") "sh" "-c" (%modules-start c))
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
        (list (activation-program "kernel-module-lock"
                (list (file-append hardware-busybox "/bin/busybox") "sh" "-c"
                      "echo 1 > /proc/sys/kernel/modules_disabled"))))))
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

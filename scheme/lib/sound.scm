;; D-Bus and sound for the desktop (Phase 27 step 5), against glibc.
;; Service types: scheme/lib/services/desktop.scm. Chain entry:
;; scheme/chains/desktop.scm.
;;
;; - D-Bus 1.16: dbus-daemon for the system bus (dbus-service-type) and
;;   for each session (dbus-run-session, from the session script), and
;;   libdbus. Its sockets and machine ID are under /run and /var
;;   (/var/lib/dbus/machine-id, made at activation); its own policy files
;;   stay in the store, and /etc/dbus-1/system.conf adds /etc/dbus-1/system.d.
;; - ALSA's library (the kernel's sound devices), Lua 5.5 (WirePlumber's
;;   scripts; Lua's Makefile builds a static library, so ruix writes its
;;   lua.pc), PipeWire 1.6 (sound, and screens for screen sharing) with its
;;   PulseAudio server (pipewire-pulse) and ALSA plugin, and WirePlumber
;;   0.5, its session manager. PipeWire is built with Meson's
;;   auto_features disabled and only what is named enabled (and its own
;;   defaults, less Flatpak and the JACK library): ALSA devices
;;   (found through libudev-zero; its ALSA monitor does not wait for udev's
;;   SOUND_INITIALIZED, which no rules set here), the audio converters and
;;   mixer, D-Bus and the video converter.
;;
;; Archives as served (2026-12-20): dbus.freedesktop.org, alsa-project.org,
;; lua.org; freedesktop.org's GitLab archives of PipeWire's and
;; WirePlumber's tags (neither publishes release tarballs).
(import "text.scm")

(define dbus-package "dbus-1.16.6")
(define alsa-lib-package "alsa-lib-1.2.16.1")
(define lua-package "lua-5.5.1")
(define pipewire-package "pipewire-1.6.12")
(define wireplumber-package "wireplumber-0.5.21")

(define %sound-requires
  (append %text-requires
          (list (list pipewire-package alsa-lib-package dbus-package libudev-zero-package)
                (list wireplumber-package pipewire-package glib-package))))
(define (sound-inputs . names) (pkg-config-inputs %sound-requires names))

;; Lua's own Makefile, with the glibc compiler, position-independent code
;; (WirePlumber's Lua module is a shared library) and the store prefix.
(define %lua-configure
  (string-append
   "sed -i \"s|^CC= gcc|CC= ${CC}|; s|^CFLAGS= -O2|CFLAGS= -O2 -fPIC|\" src/Makefile && "
   "sed -i \"s|^INSTALL_TOP= /usr/local|INSTALL_TOP= ${PREFIX}|\" Makefile"))
(define %lua-pc
  (string-append
   "mkdir -p \"${PREFIX}/lib/pkgconfig\"\n"
   "printf 'prefix=%s\\nlibdir=${prefix}/lib\\nincludedir=${prefix}/include\\n\\n"
   "Name: Lua\\nDescription: The Lua language\\nVersion: 5.5.1\\n"
   "Libs: -L${libdir} -llua -lm\\nCflags: -I${includedir}\\n' \"${PREFIX}\" "
   "> \"${PREFIX}/lib/pkgconfig/lua-5.5.pc\"\n"
   "ln -s lua-5.5.pc \"${PREFIX}/lib/pkgconfig/lua.pc\""))

(define sound
  (declarations
   text
   (security-identity dbus-package "cpe:2.3:a:freedesktop:dbus:1.16.6")
   (security-identity alsa-lib-package "cpe:2.3:a:alsa-project:alsa-lib:1.2.16.1")
   (security-identity lua-package "cpe:2.3:a:lua:lua:5.5.1")
   (security-identity pipewire-package "cpe:2.3:a:pipewire_project:pipewire:1.6.12")
   (security-identity wireplumber-package "cpe:2.3:a:freedesktop:wireplumber:0.5.21")
   (meson-package dbus-package "dbus-1.16.6.tar.xz"
                  "b22886548ec21a2a8347b47f32f0b97ec911c4cac86c421dc1e9ac52ed4d354a"
                  (list "https://dbus.freedesktop.org/releases/dbus/dbus-1.16.6.tar.xz")
                  (apply build-inputs (sound-inputs expat-package))
                  (configure-flags "-Dlocalstatedir=/var" "-Druntime_dir=/run"
                                   "-Dsystem_socket=/run/dbus/system_bus_socket"
                                   "-Dsystem_pid_file=/run/dbus/pid" "-Dsession_socket_dir=/tmp"
                                   "-Ddbus_user=messagebus" "-Dsystemd=disabled"
                                   "-Dapparmor=disabled" "-Dselinux=disabled" "-Dlibaudit=disabled"
                                   "-Dx11_autolaunch=disabled" "-Ddoxygen_docs=disabled"
                                   "-Dducktype_docs=disabled" "-Dxml_docs=disabled"
                                   "-Dqt_help=disabled" "-Dmodular_tests=disabled")
                  ;; /run/dbus is made at activation, not installed.
                  (prepare-commands "sed -i \"/runstatedir \\/ 'dbus',/d\" bus/meson.build"))
   (gnu-package alsa-lib-package "alsa-lib-1.2.16.1.tar.bz2"
                "f740db7f488255944ffd4428416ee3390a96742856916433df468c281436480e"
                (list "https://www.alsa-project.org/files/pub/lib/alsa-lib-1.2.16.1.tar.bz2")
                (configure-flags "--disable-static" "--disable-python"))
   (gnu-package lua-package "lua-5.5.1.tar.gz"
                "1c4b4068d67061f2a2231ad2b5422e77acea1487ea9890f6320af614f4373dce"
                (list "https://www.lua.org/ftp/lua-5.5.1.tar.gz")
                (configure-command %lua-configure)
                (test-target "test")
                (post-install-commands %lua-pc))
   (meson-package pipewire-package "pipewire-1.6.12.tar.bz2"
                  "21f8e48f8cd0eaf9ade514c5088c267317d2e99c947277841a8480e721147e23"
                  (list "https://gitlab.freedesktop.org/pipewire/pipewire/-/archive/1.6.12/pipewire-1.6.12.tar.bz2")
                  (apply build-inputs (sound-inputs alsa-lib-package dbus-package libudev-zero-package))
                  (configure-flags "-Dauto_features=disabled" "-Dsession-managers=[]"
                                   "-Dexamples=disabled" "-Dman=disabled" "-Ddocs=disabled"
                                   "-Dtests=enabled" "-Dspa-plugins=enabled" "-Dsupport=enabled"
                                   "-Dalsa=enabled" "-Dpipewire-alsa=enabled" "-Dudev=enabled"
                                   "-Daudiomixer=enabled" "-Daudioconvert=enabled"
                                   "-Dcontrol=enabled" "-Dvolume=enabled" "-Ddbus=enabled"
                                   "-Dvideoconvert=enabled" "-Dlegacy-rtkit=false"
                                   "-Dflatpak=disabled" "-Dpipewire-jack=disabled"
                                   "-Dsystemd-system-service=disabled"
                                   "-Dsystemd-user-service=disabled")
                  ;; Its ALSA monitor waits for udev's rules to mark each
                  ;; card SOUND_INITIALIZED; libudev-zero has no rules, so it
                  ;; would never see a card. A card's device files are there
                  ;; once the kernel has set it up.
                  (prepare-commands
                   (string-append
                    "test \"$(grep -c 'udev_device_get_property_value(udev_device, \"SOUND_INITIALIZED\") == NULL' spa/plugins/alsa/alsa-udev.c)\" = 1 && "
                    "sed -i '/udev_device_get_property_value(udev_device, \"SOUND_INITIALIZED\") == NULL/,+1d' spa/plugins/alsa/alsa-udev.c && "
                    "! grep -q SOUND_INITIALIZED spa/plugins/alsa/alsa-udev.c")))
   (meson-package wireplumber-package "wireplumber-0.5.21.tar.bz2"
                  "b5da3bbcd2c4f5cbb2527533718403b4414fd4c3e7a334cc2e4f5f5da3ee97aa"
                  (list "https://gitlab.freedesktop.org/pipewire/wireplumber/-/archive/0.5.21/wireplumber-0.5.21.tar.bz2")
                  (apply build-inputs (sound-inputs pipewire-package glib-package lua-package))
                  (configure-flags "-Dsystem-lua=true" "-Dintrospection=disabled" "-Ddoc=disabled"
                                   "-Delogind=disabled" "-Dsystemd=disabled"
                                   "-Dsystemd-system-service=false" "-Dsystemd-user-service=false"
                                   "-Ddbus-tests=false"))))

;; Commands for people on installed systems that have no Rust program ready
;; to replace them (Phase 28; docs/non-rust-packages.md says what could):
;; util-linux's mount and disk commands, and iproute2. Statically linked
;; against musl, as in userland.scm. (awk, tar and gzip are the static ones
;; the packages are built with: gawk-5.4.2, tar-1.35 and gzip-1.15 of
;; tools-x86_64.scm.)
(import "build-system.scm")

(define %kernel-headers "linux-headers-6.12.121")

(define util-linux-package "util-linux-2.42.4")
(define iproute2-package "iproute2-7.4.0")

(define userland-c
  (declarations
   (security-identity util-linux-package "cpe:2.3:a:kernel:util-linux:2.42.4")
   (security-identity iproute2-package "cpe:2.3:a:iproute2_project:iproute2:7.4.0")
   (gnu-package util-linux-package "util-linux-2.42.4.tar.xz"
                "fbd62a100ab7bb8746ba0661255c3c48185b1e9021507c624da01fbc696330ec"
                (list "https://www.kernel.org/pub/linux/utils/util-linux/v2.42/util-linux-2.42.4.tar.xz")
                (static-musl)
                (build-inputs %kernel-headers)
                (configure-flags "--disable-shared" "--enable-static" "--disable-all-programs"
                                 "--enable-libuuid" "--enable-libblkid" "--enable-libmount"
                                 "--enable-libsmartcols" "--enable-mount" "--enable-losetup"
                                 "--enable-logger"
                                 "--without-ncursesw" "--without-ncurses" "--without-tinfo"
                                 "--without-readline" "--without-python" "--without-udev"
                                 "--disable-makeinstall-chown" "--disable-makeinstall-setuid"
                                 "--disable-asciidoc" "--disable-poman" "--disable-bash-completion")
                (without-tests "they mount file systems"))
   (gnu-package iproute2-package "iproute2-7.4.0.tar.xz"
                "4aeec92e1997e8a01ed67dd3677f243dd8c4342f972e82e7cd57dfdad92ec250"
                (list "https://www.kernel.org/pub/linux/utils/net/iproute2/iproute2-7.4.0.tar.xz")
                (static-musl)
                (build-inputs %kernel-headers)
                ;; Not a GNU configure; only ip and bridge, whose optional
                ;; libraries (ELF, SELinux, libmnl) are left out.
                (configure-command "/bin/sh ./configure --include_dir \"${PWD}/include\"")
                (make-flags "SUBDIRS='lib ip bridge'" "PREFIX=${PREFIX}" "SBINDIR=${PREFIX}/sbin"
                            "CONF_ETC_DIR=/etc/iproute2" "SHARED_LIBS=n")
                (without-tests "they configure the machine's network"))))

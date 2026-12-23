;; Commands for people on installed systems that have no Rust program ready
;; to replace them (Phase 28; docs/non-rust-packages.md says what could):
;; util-linux's mount, disk, namespace and logging commands, and iproute2.
;; Statically linked against musl, as in userland.scm. awk, tar and gzip are
;; the static ones the packages are built with (gawk-5.4.2, tar-1.35 and
;; gzip-1.15 of tools-x86_64.scm); of gzip only the three commands without
;; references.
(import "build-system.scm")

(include-text gzip-commands-sh "bash/gzip-commands.sh")

(define %kernel-headers "linux-headers-6.12.121")

(define util-linux-package "util-linux-2.42.4")
(define iproute2-package "iproute2-7.4.0")
(define gzip-package "gzip-1.15-commands")

(define userland-c
  (declarations
   (security-identity util-linux-package "cpe:2.3:a:kernel:util-linux:2.42.4")
   (security-identity iproute2-package "cpe:2.3:a:iproute2_project:iproute2:7.4.0")
   (system-step gzip-package gzip-commands-sh (list) "" "" (list) (list) (list) (list))
   (gnu-package util-linux-package "util-linux-2.42.4.tar.xz"
                "fbd62a100ab7bb8746ba0661255c3c48185b1e9021507c624da01fbc696330ec"
                (list "https://www.kernel.org/pub/linux/utils/util-linux/v2.42/util-linux-2.42.4.tar.xz")
                (static-musl)
                (build-inputs %kernel-headers)
                (configure-flags "--disable-shared" "--enable-static" "--disable-liblastlog2"
                                 "--disable-agetty" "--disable-login" "--disable-nologin"
                                 "--disable-sulogin" "--disable-su" "--disable-runuser"
                                 "--disable-chfn-chsh" "--disable-vipw" "--disable-wall" "--disable-write"
                                 "--without-ncursesw" "--without-ncurses" "--without-tinfo"
                                 "--without-readline" "--without-python" "--without-udev"
                                 "--disable-makeinstall-chown" "--disable-makeinstall-setuid"
                                 "--disable-asciidoc" "--disable-poman" "--disable-bash-completion")
                ;; Only these; the build fails if one is missing.
                (post-install-commands "
mkdir \"${PREFIX}/keep\"
for program in blkid blockdev dmesg fdisk findmnt flock fstrim hwclock logger losetup lsblk \
    lscpu lsns mkswap mount nsenter setsid sfdisk swapoff swapon umount unshare wipefs; do
    if [ -e \"${PREFIX}/bin/${program}\" ]; then mv \"${PREFIX}/bin/${program}\" \"${PREFIX}/keep/\"
    else mv \"${PREFIX}/sbin/${program}\" \"${PREFIX}/keep/\"; fi
done
rm -rf \"${PREFIX}/bin\" \"${PREFIX}/sbin\" \"${PREFIX}/lib\" \"${PREFIX}/include\" \"${PREFIX}/share\"
mv \"${PREFIX}/keep\" \"${PREFIX}/bin\"
")
                (without-tests "they mount file systems"))
   (gnu-package iproute2-package "iproute2-7.4.0.tar.xz"
                "4aeec92e1997e8a01ed67dd3677f243dd8c4342f972e82e7cd57dfdad92ec250"
                (list "https://www.kernel.org/pub/linux/utils/net/iproute2/iproute2-7.4.0.tar.xz")
                (static-musl)
                (build-inputs %kernel-headers)
                ;; Not a GNU configure; only ip and bridge, whose optional
                ;; libraries (ELF, SELinux, libmnl) are left out.
                (prepare-commands "sed -i -e 's/^SUBDIRS=.*/SUBDIRS=lib ip bridge/' -e \"s|^CC := gcc|CC := ${CC}|\" Makefile")
                (configure-command "/bin/sh ./configure --include_dir \"${PWD}/include\"")
                (make-flags "PREFIX=@output:out" "SBINDIR=@output:out/sbin"
                            "CONF_ETC_DIR=/etc/iproute2" "SHARED_LIBS=n")
                (without-tests "they configure the machine's network"))))

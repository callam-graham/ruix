;; Phase 7 R2.12, step 2: the Phase 3-5 system packages rebuilt on the R2
;; toolchain: musl 1.2.6 (with its dynamic loader), BusyBox 1.38.0, zlib
;; 1.4, OpenSSL 3.5.10 (static libcrypto), OpenSSH 10.6p2 and the Linux
;; 6.12.121 API headers, and the core profile the Phase 5 image boots. The
;; configurations of the Buildroot-SDK-era recipes (bootstrap/examples,
;; crates/source/src/bin/ruix-*-build.rs), at the versions and with the
;; security patches of the 2026-12-09 update, but compiled by the native
;; GCC 13.4.0 with the x86_64 build tools (scheme/lib/tools-x86_64.scm),
;; under bash 5.2 as /bin/sh, with no Buildroot SDK, BusyBox, musl-loader or
;; host make seed. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tools-x86_64.scm")

(include-text musl-1.2.6-system-sh "bash/musl-1.2.6-system.sh")
(include-text busybox-1.38.0-sh "bash/busybox-1.38.0.sh")
(include-text busybox-1.38.0-ntpd-sh "bash/busybox-1.38.0-ntpd.sh")
(include-text busybox-1.38.0-passwd-sh "bash/busybox-1.38.0-passwd.sh")
(include-text zlib-1.4-check-sh "bash/zlib-1.4-check.sh")
(include-text busybox-config "../../bootstrap/busybox/ruix.config")
(include-text busybox-1.38.0-security-patch "bash/busybox-1.38.0-security.patch")
(include-text zlib-1.4-sh "bash/zlib-1.4.sh")
(include-text openssh-10.6p2-sh "bash/openssh-10.6p2.sh")
(include-text openssl-3.5.10-sh "bash/openssl-3.5.10.sh")
(include-text linux-headers-6.12.121-sh "bash/linux-headers-6.12.121.sh")

;; The system C library, its name as an input label and package.
(define system-musl "musl-1.2.6")
;; Programs linked against the system musl need its dynamic loader to run
;; during the build (configure test programs) and in the audit.
(define system-musl-mounts
  (list (runtime-mount "/lib/ld-musl-x86_64.so.1" system-musl "lib/libc.so")
        (runtime-mount "/lib/libc.so" system-musl "lib/libc.so")))

;; One system step under bash 5.2: `archives` are pinned sources linked
;; into DISTFILES; `unpacked`/`dir`, when not "", an orchestrator-unpacked
;; tree moved into place by the script; `files` further generated files.
;; A package's test suite as its own derivation, `<name>-check` (Phase 17):
;; the package's build script with `check-script` appended, which
;; redefines src_install to run the tests and write check.log. Building it
;; runs an ordinary build and then the tests; the package itself is
;; unchanged, so recorded outputs stay valid. The other arguments are the
;; package's own `system-step` arguments.
(define (system-check-step name script check-script archives unpacked dir files tools env mounts)
  (system-step (string-append name "-check") (string-append script check-script)
               archives unpacked dir files tools env mounts))
(define (system-step name script archives unpacked dir files tools env mounts)
  (live-bootstrap-shell-step
   "bash-5.2.15" name "" "ruix.sh" archives
   (cons (generated-file "step/ruix.sh" script) files)
   (append tools x86-tools x86-old-tools)
   (append (list (environment "SRC_DIR" dir)) x86-cc-env env)
   (if (equal? unpacked "") (list) (list (list "src-tree" unpacked)))
   (if (equal? unpacked "") (list) (list (copy-tree "src-tree" dir (string-append "src/" dir) "writable")))
   mounts))

;; The profile the Phase 5 image boots (bootstrap/test-qemu-boot.sh): the
;; BusyBox, musl-loader and OpenSSH entries of the Phase 3-5 full core
;; profile, as symlinks into the packages, assembled by staging operations
;; and copied out by coreutils (no ruix-profile helper). The uutils entries
;; (bin/coreutils, bin/echo) need the source-built Rust: they are in
;; full-core-profile (uutils.scm, R5); OpenSSH links libcrypto statically,
;; so there is no lib/libcrypto.so.3. `extra` lists further (label package)
;; inputs for the links.
(define core-profile-links
  (list (list "bin/busybox" "busybox" "bin/busybox")
        (list "bin/sh" "busybox" "bin/busybox")
        (list "bin/ip" "busybox" "bin/busybox")
        (list "lib/ld-musl-x86_64.so.1" "musl" "lib/libc.so")
        (list "bin/ssh" "ssh" "bin/ssh")
        (list "bin/ssh-keygen" "ssh" "bin/ssh-keygen")
        (list "sbin/sshd" "ssh" "sbin/sshd")
        (list "libexec/sshd-session" "ssh" "libexec/sshd-session")
        (list "libexec/sshd-auth" "ssh" "libexec/sshd-auth")))
(define (system-profile name links extra)
  (package name ruix-system
    (phase-derivation-with-mounts
     "coreutils" "bin/cp"
     (append (list (package-input "coreutils" "coreutils-9.4" "out")
                   (package-input "busybox" "busybox-1.38.0" "out")
                   (package-input "musl" system-musl "out")
                   (package-input "ssh" "openssh-10.6p2" "out"))
             (map (lambda (input) (package-input (car input) (cadr input) "out")) extra))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "assemble" (list "@input:coreutils/bin/cp" "-P" "-R" "profile/." "@output:out") (list)
       (append (list "coreutils" "busybox" "musl" "ssh") (map car extra)) (list "out")
       (list) (configure-options) (working-directory "@build") (list) (list)
       (append (map mkdir (list "profile" "profile/bin" "profile/sbin" "profile/lib" "profile/libexec"))
               ;; A link with no package ("") points at an absolute path
               ;; of the running machine (desktop-profile's lib/modules).
               (map (lambda (link)
                      (symlink (if (equal? (cadr link) "")
                                   (caddr link)
                                   (string-append "@input:" (cadr link) "/" (caddr link)))
                               (string-append "profile/" (car link))))
                    links))))
     ;; The linked programs are dynamic: the input audit resolves their
     ;; loader here.
     (list (runtime-mount "/lib/ld-musl-x86_64.so.1" "musl" "lib/libc.so")
           (runtime-mount "/lib/libc.so" "musl" "lib/libc.so")))))
(define core-profile (system-profile "core-profile" core-profile-links (list)))

;; The demo-only setgroups shim the Phase 5 QEMU gate preloads into sshd
;; (bootstrap/setgroups-shim.c; see bootstrap/test-qemu-boot.sh), compiled
;; by GCC 13.4.0 against the system musl, replacing a host-compiled seed.
;; Never for real systems (it stops sshd from setting and dropping
;; groups); openssh-service-type does not use it.
(include-text setgroups-shim-c "../../bootstrap/setgroups-shim.c")
(define setgroups-shim
  (package "setgroups-shim" ruix-system
    (phase-derivation
     "gcc" "bin/gcc"
     (list (package-input "gcc" "gcc-13.4.0" "out")
           (package-input "binutils" "binutils-2.43.1" "out")
           (package-input "musl" system-musl "out"))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "compile"
       (list "@input:gcc/bin/gcc" "--sysroot=@input:musl" "-shared" "-fPIC" "-O2" "-Wall" "-Werror"
             "-o" "@output:out/setgroups-shim.so" "setgroups-shim.c")
       (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin"))
       (list "gcc" "binutils" "musl") (list "out")
       (list) (configure-options) (working-directory "@build")
       (list (generated-file "setgroups-shim.c" setgroups-shim-c)))))))

(define system-x86_64
  (declarations
   tools-x86_64-2
   (source "openssl-3.5.10.tar.gz" "809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03"
           (list "https://github.com/openssl/openssl/releases/download/openssl-3.5.10/openssl-3.5.10.tar.gz")
           "source")
   (unpack "openssl-3.5.10-source" ruix-system "openssl-3.5.10.tar.gz" "tar.gz")
   (source "busybox-1.38.0.tar.bz2" "34f9ea6ff8636f2c9241153b9114eefa9e65674a45318ae1ef95bb5f31c53bb2"
           (list "https://busybox.net/downloads/busybox-1.38.0.tar.bz2"
                 "https://sources.buildroot.net/busybox/busybox-1.38.0.tar.bz2")
           "source")
   (source "zlib-1.4.tar.xz" "4f11c512053d7bab8d9e9b89bde3575add3e4c50a383b42ef6cb837035fc5a7c"
           (list "https://zlib.net/zlib-1.4.tar.xz"
                 "https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz"
                 "https://sources.buildroot.net/libzlib/zlib-1.4.tar.xz")
           "source")
   (source "openssh-10.6p2.tar.gz" "9ae44872090cf2f06b3cf9ff147e7f16f309671340763ed2f99248398ae29d5b"
           (list "https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.6p2.tar.gz") "source")
   (source "linux-6.12.121.tar.xz" "7b2d2012e6ec4014dd5c4762100e110bc48ee03852ca687afde8a21e85d62608"
           (list "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.121.tar.xz") "source")
   (unpack "zlib-1.4-source" ruix-system "zlib-1.4.tar.xz" "tar.xz")
   (unpack "openssh-10.6p2-source" ruix-system "openssh-10.6p2.tar.gz" "tar.gz")
   (system-step system-musl musl-1.2.6-system-sh (list "musl-1.2.6.tar.gz") "" "" (list musl-patch)
                (list "linux-headers-6.12.121")
                (list (environment "LINUX_HEADERS" "@input:linux-headers-6.12.121")) (list))
   (system-step "busybox-1.38.0" busybox-1.38.0-sh (list "busybox-1.38.0.tar.bz2") "" ""
                (list (generated-file "busybox.config" busybox-config)
                      (generated-file "step/busybox-1.38.0-security.patch" busybox-1.38.0-security-patch))
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   ;; The same BusyBox with its NTP daemon, for the ntp service
   ;; (services/base.scm); the system BusyBox stays as recorded.
   (system-step "busybox-1.38.0-ntpd" busybox-1.38.0-ntpd-sh (list "busybox-1.38.0.tar.bz2") "" ""
                (list (generated-file "busybox.config" busybox-config)
                      (generated-file "step/busybox-1.38.0-security.patch" busybox-1.38.0-security-patch))
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   ;; Only passwd, for privileged-program-service-type (people change
   ;; their own passwords).
   (system-step "busybox-1.38.0-passwd" busybox-1.38.0-passwd-sh (list "busybox-1.38.0.tar.bz2") "" ""
                (list (generated-file "step/busybox-1.38.0-security.patch" busybox-1.38.0-security-patch))
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-step "zlib-1.4" zlib-1.4-sh (list) "zlib-1.4-source" "zlib-1.4" (list)
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-check-step "zlib-1.4" zlib-1.4-sh zlib-1.4-check-sh (list) "zlib-1.4-source" "zlib-1.4" (list)
                      (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                      system-musl-mounts)
   ;; Static libcrypto, for OpenSSH and Linux's certificate tools.
   (system-step "openssl-3.5.10" openssl-3.5.10-sh (list) "openssl-3.5.10-source" "openssl-3.5.10" (list)
                (list system-musl "perl-5.42.3")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-step "openssh-10.6p2" openssh-10.6p2-sh (list) "openssh-10.6p2-source" "openssh-10.6p2" (list)
                (list system-musl "zlib-1.4" "openssl-3.5.10")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "ZLIB" "@input:zlib-1.4")
                      (environment "OPENSSL" "@input:openssl-3.5.10"))
                system-musl-mounts)
   (system-step "linux-headers-6.12.121" linux-headers-6.12.121-sh (list "linux-6.12.121.tar.xz") "" ""
                (list) (list) (list) (list))
   core-profile
   setgroups-shim
   ;; How NVD knows these packages (ruix lint --cve, Phase 17).
   (security-identity system-musl "cpe:2.3:a:musl-libc:musl:1.2.6")
   (security-identity "busybox-1.38.0" "cpe:2.3:a:busybox:busybox:1.38.0")
   (security-identity "busybox-1.38.0-ntpd" "cpe:2.3:a:busybox:busybox:1.38.0")
   (security-identity "busybox-1.38.0-passwd" "cpe:2.3:a:busybox:busybox:1.38.0")
   (security-identity "zlib-1.4" "cpe:2.3:a:zlib:zlib:1.4")
   (security-identity "openssl-3.5.10" "cpe:2.3:a:openssl:openssl:3.5.10")
   (security-identity "openssh-10.6p2" "cpe:2.3:a:openbsd:openssh:10.6p2")))


;; Phase 7 R2.12, step 2: the Phase 3-5 system packages rebuilt on the R2
;; toolchain: musl 1.2.5 (with its dynamic loader), BusyBox 1.37.0, zlib
;; 1.3.2, OpenSSL 3.6.0 (static libcrypto), OpenSSH 9.9p2 and the Linux
;; 6.12.73 API headers, and the core profile the Phase 5 image boots. Same versions
;; and configurations as the Buildroot-SDK-era recipes (bootstrap/examples,
;; crates/source/src/bin/ruix-*-build.rs), but compiled by the native
;; GCC 13.4.0 with the x86_64 build tools (scheme/lib/tools-x86_64.scm),
;; under bash 5.2 as /bin/sh, with no Buildroot SDK, BusyBox, musl-loader or
;; host make seed. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tools-x86_64.scm")

(include-text musl-1.2.5-system-sh "bash/musl-1.2.5-system.sh")
(include-text busybox-1.37.0-sh "bash/busybox-1.37.0.sh")
(include-text busybox-config "../../bootstrap/busybox/ruix.config")
(include-text zlib-1.3.2-sh "bash/zlib-1.3.2.sh")
(include-text openssh-9.9p2-sh "bash/openssh-9.9p2.sh")
(include-text openssl-3.6.0-sh "bash/openssl-3.6.0.sh")
(include-text linux-headers-6.12.73-sh "bash/linux-headers-6.12.73.sh")

;; The system C library, its name as an input label and package.
(define system-musl "musl-1.2.5")
;; Programs linked against the system musl need its dynamic loader to run
;; during the build (configure test programs) and in the audit.
(define system-musl-mounts
  (list (runtime-mount "/lib/ld-musl-x86_64.so.1" system-musl "lib/libc.so")
        (runtime-mount "/lib/libc.so" system-musl "lib/libc.so")))

;; One system step under bash 5.2: `archives` are pinned sources linked
;; into DISTFILES; `unpacked`/`dir`, when not "", an orchestrator-unpacked
;; tree moved into place by the script; `files` further generated files.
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
        (list "libexec/sshd-session" "ssh" "libexec/sshd-session")))
(define (system-profile name links extra)
  (package name ruix-system
    (phase-derivation-with-mounts
     "coreutils" "bin/cp"
     (append (list (package-input "coreutils" "coreutils-9.4" "out")
                   (package-input "busybox" "busybox-1.37.0" "out")
                   (package-input "musl" system-musl "out")
                   (package-input "ssh" "openssh-9.9p2" "out"))
             (map (lambda (input) (package-input (car input) (cadr input) "out")) extra))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "assemble" (list "@input:coreutils/bin/cp" "-P" "-R" "profile/." "@output:out") (list)
       (append (list "coreutils" "busybox" "musl" "ssh") (map car extra)) (list "out")
       (list) (configure-options) (working-directory "@build") (list) (list)
       (append (map mkdir (list "profile" "profile/bin" "profile/sbin" "profile/lib" "profile/libexec"))
               (map (lambda (link)
                      (symlink (string-append "@input:" (cadr link) "/" (caddr link))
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
   (source "openssl-3.6.0.tar.gz" "b6a5f44b7eb69e3fa35dbf15524405b44837a481d43d81daddde3ff21fcbb8e9"
           (list "https://github.com/openssl/openssl/releases/download/openssl-3.6.0/openssl-3.6.0.tar.gz")
           "source")
   (unpack "openssl-3.6.0-source" ruix-system "openssl-3.6.0.tar.gz" "tar.gz")
   (source "busybox-1.37.0.tar.bz2" "3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4"
           (list "https://busybox.net/downloads/busybox-1.37.0.tar.bz2"
                 "https://sources.buildroot.net/busybox/busybox-1.37.0.tar.bz2")
           "source")
   (source "zlib-1.3.2.tar.xz" "d7a0654783a4da529d1bb793b7ad9c3318020af77667bcae35f95d0e42a792f3"
           (list "https://zlib.net/zlib-1.3.2.tar.xz"
                 "https://github.com/madler/zlib/releases/download/v1.3.2/zlib-1.3.2.tar.xz"
                 "https://sources.buildroot.net/libzlib/zlib-1.3.2.tar.xz")
           "source")
   (source "openssh-9.9p2.tar.gz" "91aadb603e08cc285eddf965e1199d02585fa94d994d6cae5b41e1721e215673"
           (list "https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-9.9p2.tar.gz") "source")
   (source "linux-6.12.73.tar.xz" "4059d394cbf8e9548df36d37e0b8a80c4409ac4e14ecc5019a72a770ef7b41ba"
           (list "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.73.tar.xz") "source")
   (unpack "zlib-1.3.2-source" ruix-system "zlib-1.3.2.tar.xz" "tar.xz")
   (unpack "openssh-9.9p2-source" ruix-system "openssh-9.9p2.tar.gz" "tar.gz")
   (system-step system-musl musl-1.2.5-system-sh (list "musl-1.2.5.tar.gz") "" "" (list)
                (list "linux-headers-6.12.73")
                (list (environment "LINUX_HEADERS" "@input:linux-headers-6.12.73")) (list))
   (system-step "busybox-1.37.0" busybox-1.37.0-sh (list "busybox-1.37.0.tar.bz2") "" ""
                (list (generated-file "busybox.config" busybox-config))
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-step "zlib-1.3.2" zlib-1.3.2-sh (list) "zlib-1.3.2-source" "zlib-1.3.2" (list)
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   ;; Static libcrypto, for OpenSSH and Linux's certificate tools.
   (system-step "openssl-3.6.0" openssl-3.6.0-sh (list) "openssl-3.6.0-source" "openssl-3.6.0" (list)
                (list system-musl "perl-5.42.0")
                (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-step "openssh-9.9p2" openssh-9.9p2-sh (list) "openssh-9.9p2-source" "openssh-9.9p2" (list)
                (list system-musl "zlib-1.3.2" "openssl-3.6.0")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "ZLIB" "@input:zlib-1.3.2")
                      (environment "OPENSSL" "@input:openssl-3.6.0"))
                system-musl-mounts)
   (system-step "linux-headers-6.12.73" linux-headers-6.12.73-sh (list "linux-6.12.73.tar.xz") "" ""
                (list) (list) (list) (list))
   core-profile
   setgroups-shim))


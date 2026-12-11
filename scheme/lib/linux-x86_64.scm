;; Phase 7 R2.12, step 3: Linux 6.12.121 (x86_64_defconfig with user namespaces)
;; on the R2 toolchain, with the host libraries its build tools need:
;; libelf (elfutils 0.191) for objtool and libcrypto (OpenSSL 3.5.10, from
;; scheme/lib/system-x86_64.scm) for the certificate tools, both static.
;; Replaces the Debian bison/flex .debs, the host Perl seed and the Alpine
;; libelf/libcrypto packages. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tools-x86_64.scm")
(import "system-x86_64.scm")

(include-text elfutils-0.191-sh "bash/elfutils-0.191.sh")
(include-text linux-6.12.121-sh "bash/linux-6.12.121.sh")

;; Tools the kernel build runs besides the step-1 set.
(define linux-tools (list "perl-5.42.3" "bc-1.08.1" "flex-2.6.4" "bison-3.8.2"))
(define (linux-step stage name)
  (system-step name linux-6.12.121-sh (list "linux-6.12.121.tar.xz") "" ""
               (list)
               (append (if (equal? stage "config") (list) (list "linux-config-6.12.121"))
                       (list system-musl "elfutils-0.191" "openssl-3.5.10" "zlib-1.4")
                       linux-tools)
               (append (list (environment "LINUX_STAGE" stage)
                             (environment "MUSL" (string-append "@input:" system-musl))
                             (environment "ELF" "@input:elfutils-0.191")
                             (environment "OPENSSL" "@input:openssl-3.5.10")
                             (environment "ZLIB" "@input:zlib-1.4"))
                       (if (equal? stage "config")
                           (list)
                           (list (environment "LINUX_CONFIG" "@input:linux-config-6.12.121"))))
               (list)))

(define linux-x86_64
  (declarations
   system-x86_64
   (security-identity "linux-6.12.121" "cpe:2.3:o:linux:linux_kernel:6.12.121")
   (source "elfutils-0.191.tar.bz2" "df76db71366d1d708365fc7a6c60ca48398f14367eb2b8954efc8897147ad871"
           (list "https://sourceware.org/elfutils/ftp/0.191/elfutils-0.191.tar.bz2") "source")
   (system-step "elfutils-0.191" elfutils-0.191-sh (list "elfutils-0.191.tar.bz2") "" "" (list)
                (list system-musl "zlib-1.4")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "ZLIB" "@input:zlib-1.4"))
                system-musl-mounts)
   (linux-step "config" "linux-config-6.12.121")
   (linux-step "kernel" "linux-6.12.121")))

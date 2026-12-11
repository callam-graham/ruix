;; Phase 7 R6: the tools `ruix image` runs, built in the store on the R2
;; toolchain instead of taken from the host: e2fsprogs (mke2fs, debugfs, e2fsck),
;; mtools (the FAT boot partition), NASM, and Syslinux (BIOS: mbr.bin and
;; the installer), statically against the system musl. e2fsprogs' and
;; Syslinux's hashes are the ones kernel.org publishes; mtools' archive was
;; checked against its GNU signature (Alain Knaff, 2026-12-05); NASM
;; publishes no checksum, so its hash is the downloaded archive's.
(import "system-x86_64.scm")

(include-text e2fsprogs-1.47.4-sh "bash/e2fsprogs-1.47.4.sh")
(include-text mtools-4.0.50-sh "bash/mtools-4.0.50.sh")
(include-text nasm-3.01-sh "bash/nasm-3.01.sh")
(include-text syslinux-6.03-sh "bash/syslinux-6.03.sh")
(include-text syslinux-6.03-patch "bash/syslinux-6.03-buildroot.patch")

(define (image-tool-step name script archive tools)
  (system-step name script (list archive) "" "" (list)
               (cons system-musl tools)
               (list (environment "MUSL" (string-append "@input:" system-musl)))
               (list)))

;; The directory `ruix image --tools` takes: bin/ (mtools' commands are
;; links to its multicall binary) and share/syslinux/mbr.bin.
(define image-tools-links
  (list (list "bin/mke2fs" "e2fsprogs" "sbin/mke2fs")
        (list "bin/debugfs" "e2fsprogs" "sbin/debugfs")
        (list "bin/mformat" "mtools" "bin/mtools")
        (list "bin/mcopy" "mtools" "bin/mtools")
        (list "bin/mdir" "mtools" "bin/mtools")
        (list "bin/mattrib" "mtools" "bin/mtools")
        (list "bin/syslinux" "syslinux" "bin/syslinux")
        (list "share/syslinux/mbr.bin" "syslinux" "share/syslinux/mbr.bin")))
(define image-tools-profile
  (package "image-tools-profile" ruix-system
    (phase-derivation
     "coreutils" "bin/cp"
     (list (package-input "coreutils" "coreutils-9.4" "out")
           (package-input "e2fsprogs" "e2fsprogs-1.47.4" "out")
           (package-input "mtools" "mtools-4.0.50" "out")
           (package-input "syslinux" "syslinux-6.03" "out"))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "assemble" (list "@input:coreutils/bin/cp" "-P" "-R" "profile/." "@output:out") (list)
       (list "coreutils" "e2fsprogs" "mtools" "syslinux") (list "out")
       (list) (configure-options) (working-directory "@build") (list) (list)
       (append (map mkdir (list "profile" "profile/bin" "profile/share" "profile/share/syslinux"))
               (map (lambda (link)
                      (symlink (string-append "@input:" (cadr link) "/" (caddr link))
                               (string-append "profile/" (car link))))
                    image-tools-links)))))))

(define image-tools
  (declarations
   (security-identity "e2fsprogs-1.47.4" "cpe:2.3:a:e2fsprogs_project:e2fsprogs:1.47.4")
   (security-identity "mtools-4.0.50" "cpe:2.3:a:gnu:mtools:4.0.50")
   (source "e2fsprogs-1.47.4.tar.xz" "fd5bf388cbdbe006a3d3b318d983b2948382440acc85a87f1e7d108653e8db0b"
           (list "https://cdn.kernel.org/pub/linux/kernel/people/tytso/e2fsprogs/v1.47.4/e2fsprogs-1.47.4.tar.xz")
           "source")
   (source "mtools-4.0.50.tar.gz" "7f078accae7551c6b3a316ccd8296357329f7bbbc09583dcd1a2bbaeb081a7a4"
           (list "https://mirrors.kernel.org/gnu/mtools/mtools-4.0.50.tar.gz"
                 "https://ftp.gnu.org/gnu/mtools/mtools-4.0.50.tar.gz")
           "source")
   (source "nasm-3.01.tar.xz" "b7324cbe86e767b65f26f467ed8b12ad80e124e3ccb89076855c98e43a9eddd4"
           (list "https://www.nasm.us/pub/nasm/releasebuilds/3.01/nasm-3.01.tar.xz")
           "source")
   (image-tool-step "e2fsprogs-1.47.4" e2fsprogs-1.47.4-sh "e2fsprogs-1.47.4.tar.xz" (list))
   (image-tool-step "mtools-4.0.50" mtools-4.0.50-sh "mtools-4.0.50.tar.gz" (list))
   (image-tool-step "nasm-3.01" nasm-3.01-sh "nasm-3.01.tar.xz" (list))
   (source "syslinux-6.03.tar.xz" "26d3986d2bea109d5dc0e4f8c4822a459276cf021125e8c9f23c3cca5d8c850e"
           (list "https://cdn.kernel.org/pub/linux/utils/boot/syslinux/syslinux-6.03.tar.xz")
           "source")
   (system-step "syslinux-6.03" syslinux-6.03-sh (list "syslinux-6.03.tar.xz") "" ""
                (list (generated-file "step/syslinux-6.03-buildroot.patch" syslinux-6.03-patch))
                (list system-musl "nasm-3.01" "perl-5.42.3")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "NASM" "@input:nasm-3.01"))
                (list))
   image-tools-profile))

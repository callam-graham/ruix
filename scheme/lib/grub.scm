;; GRUB for UEFI (Phase 25): the boot loader of ruix images on UEFI
;; machines, next to Syslinux for BIOS ones (one image boots both). Built
;; against glibc for the x86_64-efi platform; after installing, grub-mkimage
;; makes share/grub/BOOTX64.EFI, a standalone image with the modules ruix's
;; boot needs built in, and only it is kept (no references). It reads
;; /grub/grub.cfg from the partition it was loaded from (the image's FAT boot partition, an EFI system
;; partition). ruix writes grub.cfg from syslinux.cfg, so both list the
;; same generations.
;;
;; GRUB's own tests boot it in QEMU; ruix's UEFI gate boots ruix images
;; with it instead (bootstrap/test-qemu-uefi.sh).
;;
;; The signature was checked on 2026-12-18: Daniel Kiper's key
;; (BE5C23209ACDDACEB20DB0A28C8189F1988C2166), in the GNU keyring.
(import "build-system.scm")

(define grub-efi-package "grub-efi-2.14")

;; The modules built into BOOTX64.EFI: partitions and file systems,
;; Linux booting, the menu, and the consoles (screen and serial).
(define %grub-efi-modules
  (list "part_msdos" "part_gpt" "fat" "ext2" "normal" "configfile" "linux" "echo" "test"
        "search" "search_label" "search_fs_uuid" "ls" "cat" "reboot" "halt" "sleep"
        "efi_gop" "all_video" "serial" "terminal" "terminfo"))

(define grub
  (declarations
   (security-identity grub-efi-package "cpe:2.3:a:gnu:grub2:2.14")
   (gnu-package grub-efi-package "grub-2.14.tar.xz"
                "bc8d3c73535b8838d8c8e2654d73edc4e6ae8c8acdb45d5df5dc9a1547446d43"
                (list "https://ftp.gnu.org/gnu/grub/grub-2.14.tar.xz"
                      "https://ftpmirror.gnu.org/gnu/grub/grub-2.14.tar.xz")
                (source-directory "grub-2.14")
                ;; Python only for configure (gentpl.py lists the platforms).
                (build-inputs "python-3.13.18")
                (configure-flags "--with-platform=efi" "--target=x86_64"
                                 "--disable-werror" "--disable-nls" "--disable-grub-mkfont"
                                 "--disable-grub-themes" "--disable-device-mapper"
                                 "--disable-liblzma" "--disable-libzfs" "--disable-grub-mount"
                                 ;; binutils' programs are not prefixed.
                                 "TARGET_CC=x86_64-unknown-linux-gnu-gcc" "TARGET_OBJCOPY=objcopy"
                                 "TARGET_STRIP=strip" "TARGET_NM=nm" "TARGET_RANLIB=ranlib")
                (without-tests "its tests boot GRUB in QEMU; bootstrap/test-qemu-uefi.sh boots ruix with it")
                ;; Only BOOTX64.EFI (and the licence) stays: ruix writes
                ;; GRUB's configuration itself, and GRUB's tools and scripts
                ;; refer to the build's compilers, which would come into
                ;; every image.
                (post-install-commands
                 (string-append
                  "\"${PREFIX}/bin/grub-mkimage\" -d \"${PREFIX}/lib/grub/x86_64-efi\" -O x86_64-efi -p /grub"
                  " -o BOOTX64.EFI " (string-join %grub-efi-modules " ") "\n"
                  "rm -rf \"${PREFIX:?}\"/*\n"
                  "mkdir -p \"${PREFIX}/share/grub\" \"${PREFIX}/share/licenses/grub\"\n"
                  "cp BOOTX64.EFI \"${PREFIX}/share/grub/BOOTX64.EFI\"\n"
                  "cp COPYING \"${PREFIX}/share/licenses/grub/\"")))))

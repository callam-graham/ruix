;; Phase 7 R2, step 1: the stage0-posix source bootstrap for x86_64.
;;
;; Upstream: https://github.com/oriansj/stage0-posix (release 1.9.1, signed by
;; Andrius Stikonas, key EDC380C0F1D53EF8D1A647F10C0331D5228A3B62). The
;; tarball bundles M2-Planet, M2libc, mescc-tools and mescc-tools-extra.
;;
;; The only executable bytes taken on trust are the two hand-auditable seeds
;; inside the signed source archive:
;;   bootstrap-seeds/POSIX/AMD64/hex0-seed           229 bytes
;;   bootstrap-seeds/POSIX/AMD64/kaem-optional-seed  618 bytes
;; kaem-optional-seed only sequences commands; hex0-seed assembles hex0 text.
;; Everything else (hex1, hex2, catm, M0, cc_amd64, M2-Planet, blood-elf, M1,
;; kaem, the mescc-tools-extra utilities) is built from source here, with no
;; host tools, shell, or libc in the sandbox. The archive is unpacked by the
;; orchestrator's builtin, so no unpacker seed is involved either.
;;
;; Upstream's own check runs as the last build step: `sha256sum -c
;; amd64.answers` must match every produced binary, and kaem --strict fails
;; the build otherwise. scheme/lib/stage0-checks.scm adds a separate
;; functional test derivation.
(import "platform.scm")

(define stage0-posix-version "1.9.1")
(define stage0-posix-dir (string-append "stage0-posix-" stage0-posix-version))
(define stage0-posix-archive (string-append stage0-posix-dir ".tar.gz"))

;; The tools stage0-posix installs into AMD64/bin, in build order.
(define stage0-posix-tools
  (list "hex2" "kaem" "catm" "M1" "M2-Planet" "M2-Mesoplanet" "blood-elf"
        "get_machine" "mkdir" "untar" "ungz" "unbz2" "unxz" "sha256sum" "match"
        "cp" "chmod" "rm" "replace" "wrap"))

(define stage0-posix-source-declarations
  (declarations
   (source stage0-posix-archive
           "f4fdda675de90ab034fd3467ef43cddff61b3d372f8e0e5c2d25d145f224226f"
           (list (string-append "https://github.com/oriansj/stage0-posix/releases/download/Release_"
                                stage0-posix-version "/" stage0-posix-archive))
           "source")
   (unpack "stage0-posix-source" ruix-system stage0-posix-archive "tar.gz")))

;; Build the toolchain for one stage0 architecture directory ("AMD64" or
;; "x86"). `kaem-file` is upstream's top-level script for that architecture.
(define (stage0-posix-for name arch kaem-file)
  (declarations
   stage0-posix-source-declarations
   (package name ruix-system
     (phase-derivation
      "source" (string-append stage0-posix-dir "/bootstrap-seeds/POSIX/" arch "/kaem-optional-seed")
      (list (package-input "source" "stage0-posix-source" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "bootstrap"
        (list (string-append "./bootstrap-seeds/POSIX/" arch "/kaem-optional-seed") kaem-file)
        (list)
        (list "source")
        (list "out")
        (install-files "out"
                       (map (lambda (tool) (string-append "src/" arch "/bin/" tool)) stage0-posix-tools)
                       (map (lambda (tool) (string-append "bin/" tool)) stage0-posix-tools))
        (configure-options)
        (working-directory "@build/src")
        (list)
        (list)
        (list (copy-tree "source" stage0-posix-dir "src" "writable"))))))))

;; The x86_64 toolchain (R2.1).
(define stage0-posix (stage0-posix-for "stage0-posix" "AMD64" "kaem.amd64"))
;; The 32-bit x86 toolchain. live-bootstrap's chain past GNU Mes is only
;; tested on x86, so R2 builds the C bootstrap as i386 code; the build host
;; kernel must run 32-bit x86 executables (CONFIG_IA32_EMULATION).
(define stage0-posix-x86 (stage0-posix-for "stage0-posix-x86" "x86" "kaem.x86"))

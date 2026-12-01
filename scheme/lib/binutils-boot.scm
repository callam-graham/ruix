;; Phase 7 R2, step 7: binutils 2.30 for i686, built by the musl-linked tcc
;; (scheme/lib/bash/binutils-2.30.sh).
(import "platform.scm")
(import "live-bootstrap.scm")
(import "musl-tools.scm")

(include-text binutils-2.30-sh "bash/binutils-2.30.sh")

(define binutils-boot
  (declarations
   musl-tools
   (source "binutils-2.30.tar.xz" "6e46b8aeae2f727a36f0bd9505e405768a72218f1796f0d09757d45209871ae6"
           (gnu-mirror "binutils/binutils-2.30.tar.xz") "source")
   (live-bootstrap-bash-step
    "binutils-2.30" "binutils-2.30" "ruix.sh" (list "binutils-2.30.tar.xz")
    (list (generated-file "step/ruix.sh" binutils-2.30-sh))
    musl-tools-4
    (list (environment "TARGET" musl-triplet)
          (environment "LIBDIR" (string-append "@output:out/lib/" musl-triplet))))))

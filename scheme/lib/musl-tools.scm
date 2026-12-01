;; Phase 7 R2, step 6: tools that pregenerated configure scripts need
;; (grep, awk, cmp/diff) and m4, built by the musl-linked tcc with
;; live-bootstrap's makefiles and pass scripts (each step's default stage
;; functions or its own pass1.sh; gawk's is adapted to keep its
;; pregenerated parser).
(import "platform.scm")
(import "live-bootstrap.scm")
(import "musl-boot.scm")

;; The musl-targeting compiler and the C library its paths name.
(define musl-compiler (list "tcc-0.9.27-musl" "musl-1.1.24"))
;; sed and bzip2 rebuilt against musl (live-bootstrap's pass2): the Mes C
;; library sed mishandles the scripts autoconf's config.status generates.
(define musl-tools-00 (append musl-compiler bash-tools))
;; tar likewise: the Mes C library's utime() is a stub, so the first tar
;; cannot restore mtimes, which makes later builds' make decisions vary.
(define musl-tools-0 (append (list "tar-1.12-musl" "sed-4.0.9-musl" "bzip2-1.0.8-musl") musl-tools-00))

(define (musl-tool-step step archive tools)
  (live-bootstrap-bash-step step step "pass1.sh" (list archive) (list) tools (list)))
(define (musl-rebuild-step name step archive tools)
  (live-bootstrap-bash-step name step "pass2.sh" (list archive) (list) tools (list)))
;; A step whose pass1.sh is replaced by a ruix-adapted script.
(define (musl-tool-step-with step archive script tools)
  (live-bootstrap-bash-step step step "ruix.sh" (list archive)
                            (list (generated-file "step/ruix.sh" script)) tools (list)))
(include-text gawk-3.0.4-sh "bash/gawk-3.0.4.sh")
(include-text tar-1.12-musl-sh "bash/tar-1.12-musl.sh")

(define musl-tools-1 (cons "grep-2.4" musl-tools-0))
(define musl-tools-2 (cons "gawk-3.0.4" musl-tools-1))
(define musl-tools-3 (cons "diffutils-2.7" musl-tools-2))
(define musl-tools-4 (cons "m4-1.4.7" musl-tools-3))

(define musl-tools
  (declarations
   musl-boot
   (source "grep-2.4.tar.gz" "a32032bab36208509466654df12f507600dfe0313feebbcd218c32a70bf72a16"
           (gnu-mirror "grep/grep-2.4.tar.gz") "source")
   (source "gawk-3.0.4.tar.gz" "5cc35def1ff4375a8b9a98c2ff79e95e80987d24f0d42fdbb7b7039b3ddb3fb0"
           (gnu-mirror "gawk/gawk-3.0.4.tar.gz") "source")
   (source "diffutils-2.7.tar.gz" "d5f2489c4056a31528e3ada4adacc23d498532b0af1a980f2f76158162b139d6"
           (gnu-mirror "diffutils/diffutils-2.7.tar.gz") "source")
   (source "m4-1.4.7.tar.bz2" "a88f3ddaa7c89cf4c34284385be41ca85e9135369c333fdfa232f3bf48223213"
           (gnu-mirror "m4/m4-1.4.7.tar.bz2") "source")
   (live-bootstrap-bash-step "tar-1.12-musl" "tar-1.12" "ruix.sh" (list "tar-1.12.tar.gz")
                             (list (generated-file "step/ruix.sh" tar-1.12-musl-sh))
                             musl-tools-00 (list))
   (musl-rebuild-step "sed-4.0.9-musl" "sed-4.0.9" "sed-4.0.9.tar.gz" musl-tools-00)
   (musl-rebuild-step "bzip2-1.0.8-musl" "bzip2-1.0.8" "bzip2-1.0.8.tar.gz" musl-tools-00)
   (musl-tool-step "grep-2.4" "grep-2.4.tar.gz" musl-tools-0)
   (musl-tool-step-with "gawk-3.0.4" "gawk-3.0.4.tar.gz" gawk-3.0.4-sh musl-tools-1)
   (musl-tool-step "diffutils-2.7" "diffutils-2.7.tar.gz" musl-tools-2)
   (musl-tool-step "m4-1.4.7" "m4-1.4.7.tar.bz2" musl-tools-3)))

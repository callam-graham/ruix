;; Phase 7 R2, step 5: musl 1.1.24 and a musl-linked TinyCC (i386), as in
;; live-bootstrap's bash-era steps (musl passes 1-3, tcc passes 2-4).
;; tcc-0.9.27 is rebuilt with
;; live-bootstrap's patches (tcc-0.9.27-mes, still on the Mes C library)
;; and compiles musl; tcc-0.9.26 then compiles a tcc that targets that musl, which
;; recompiles itself; musl is rebuilt by the musl-linked tcc, and tcc once
;; more against the rebuilt musl; then musl is built with its ctype and iconv
;; code and tcc a last time against it. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "kaem-tools.scm")

(define musl-triplet "i686-unknown-linux-musl")
(define (musl-libdir label) (string-append "@input:" label "/lib/" musl-triplet))
(include-text musl-1.1.24-sh "bash/musl-1.1.24.sh")
(include-text tcc-0.9.27-musl-sh "bash/tcc-0.9.27-musl.sh")
(include-text tcc-0.9.27-mes-sh "bash/tcc-0.9.27-mes.sh")

;; Everything built so far, bash first.
(define bash-tools (cons "bash-2.05b" kaem-tools-8))

;; Put `tool` first on PATH, without listing it twice.
(define (tools-with tool tools)
  (cons tool (filter (lambda (t) (not (equal? t tool))) tools)))

(define (musl-step name compiler disable-ctype)
  (live-bootstrap-bash-step
   name "musl-1.1.24" "ruix.sh" (list "musl-1.1.24.tar.gz")
   (list (generated-file "step/ruix.sh" musl-1.1.24-sh))
   (tools-with compiler bash-tools)
   (list (environment "LIBDIR" (string-append "@output:out/lib/" musl-triplet))
         (environment "MUSL_DISABLE_CTYPE" disable-ctype))))

;; `boot-runtime` lists what the boot compiler's built-in paths name (its
;; headers and C library), which must be declared to be visible.
(define (tcc-musl-step name boot-compiler boot-runtime boot-libtcc1 musl)
  (live-bootstrap-bash-step
   name "tcc-0.9.27" "ruix.sh" (list "tcc-0.9.27.tar.bz2")
   (list (generated-file "step/ruix.sh" tcc-0.9.27-musl-sh))
   (append (list boot-compiler musl) boot-runtime bash-tools)
   (list (environment "TCC_BOOT" (if (equal? boot-compiler "tcc-0.9.26") "tcc-0.9.26" "tcc-musl"))
         (environment "BOOT_LIBTCC1" (string-append "@input:" boot-compiler "/" boot-libtcc1))
         (environment "MUSL_LIBDIR" (musl-libdir musl))
         (environment "MUSL_INCDIR" (string-append "@input:" musl "/include")))))

(define musl-boot
  (declarations
   kaem-tools
   (source "musl-1.1.24.tar.gz" "1370c9a812b2cf2a7d92802510cca0058cc37e66a7bedd70051f0a34015022a3"
           (list "https://musl.libc.org/releases/musl-1.1.24.tar.gz") "source")
   (live-bootstrap-bash-step
    "tcc-0.9.27-mes" "tcc-0.9.27" "ruix.sh" (list "tcc-0.9.27.tar.bz2")
    (list (generated-file "step/ruix.sh" tcc-0.9.27-mes-sh))
    (cons "tcc-0.9.26" bash-tools)
    (list (environment "MES_LIBDIR" "@input:tcc-0.9.27/lib/mes")
          (environment "MES_INCDIR" "@input:mes-x86/include/mes")))
   (musl-step "musl-1.1.24-mes" "tcc-0.9.27-mes" "1")
   (tcc-musl-step "tcc-0.9.27-musl-boot" "tcc-0.9.26" (list) "lib/mes/tcc/libtcc1.a" "musl-1.1.24-mes")
   (musl-step "musl-1.1.24-tcc" "tcc-0.9.27-musl-boot" "1")
   (tcc-musl-step "tcc-0.9.27-musl-boot2" "tcc-0.9.27-musl-boot" (list "musl-1.1.24-mes")
                  "lib/tcc/libtcc1.a" "musl-1.1.24-tcc")
   ;; live-bootstrap's musl pass3: with tools linked against musl, the ctype
   ;; and iconv sources are no longer disabled (binutils needs towlower).
   (musl-step "musl-1.1.24" "tcc-0.9.27-musl-boot2" "0")
   (tcc-musl-step "tcc-0.9.27-musl" "tcc-0.9.27-musl-boot2" (list "musl-1.1.24-tcc")
                  "lib/tcc/libtcc1.a" "musl-1.1.24")))

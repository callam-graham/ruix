;; Phase 7 R2, step 3: TinyCC, built by MesCC from the i386 Mes.
;;
;; tcc-0.9.26 is janneke's Mes fork of TinyCC (tcc-0.9.26-1147-gee75a10c),
;; built as in live-bootstrap: MesCC compiles tcc-mes, which bootstraps
;; tcc-boot0..2 while rebuilding the Mes C library each round. The script
;; is scheme/lib/kaem/tcc-0.9.26.kaem.
;;
;; Output layout:
;;   bin/tcc (= tcc-0.9.26), bin/tcc-mes, bin/tcc-boot0, bin/tcc-boot1
;;   lib/mes/      crt1.o, crti.o, crtn.o, libc.a, libgetopt.a, tcc/libtcc1.a
;; The compiler's built-in paths name this output's lib/mes and the Mes
;; headers in the mes-x86 output (include/mes).
(import "platform.scm")
(import "stage0-posix.scm")
(import "live-bootstrap.scm")
(import "mes.scm")
(include-text tcc-0.9.26-kaem "kaem/tcc-0.9.26.kaem")

(define tcc-0.9.26-dir "tcc-0.9.26-1147-gee75a10c")
(define tcc-0.9.26-archive (string-append tcc-0.9.26-dir ".tar.gz"))

(define tcc-0.9.26
  (declarations
   mes-x86
   simple-patch
   (source tcc-0.9.26-archive
           "6b8cbd0a5fed0636d4f0f763a603247bc1935e206e1cc5bda6a2818bab6e819f"
           (list (string-append "https://lilypond.org/janneke/tcc/" tcc-0.9.26-archive)
                 (string-append "https://files.bootstrapping.world/" tcc-0.9.26-archive))
           "source")
   (unpack "tcc-0.9.26-source" ruix-system tcc-0.9.26-archive "tar.gz")
   (package "tcc-0.9.26" ruix-system
     (phase-derivation
      "stage0" "bin/kaem"
      (list (package-input "stage0" "stage0-posix-x86" "out")
            (package-input "mes" "mes-x86" "out")
            (package-input "spatch" "simple-patch" "out")
            (package-input "lb" "live-bootstrap-source" "out")
            (package-input "mes-src" "mes-source" "out")
            (package-input "tcc-src" "tcc-0.9.26-source" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "build"
        (list "@input:stage0/bin/kaem" "--verbose" "--strict" "--file" "tcc.kaem")
        (list (environment "PATH" "@output:out/bin:@input:spatch/bin:@input:stage0/bin")
              (environment "ARCH" "x86")
              (environment "BUILD" "@build")
              (environment "PREFIX" "@output:out")
              (environment "BINDIR" "@output:out/bin")
              (environment "LIBDIR" "@output:out/lib/mes")
              (environment "INCDIR" "@input:mes/include/mes")
              (environment "MES_BINDIR" "@input:mes/bin")
              (environment "MES_LIBDIR" "@input:mes/lib/mes")
              (environment "MES_PKG" mes-dir)
              (environment "MES_PREFIX" (mes-prefix "mes"))
              (environment "GUILE_LOAD_PATH" (mes-load-path "mes"))
              (environment "PATCHES" (string-append (live-bootstrap-step "lb" "tcc-0.9.26") "/simple-patches")))
        (list "stage0" "mes" "spatch" "lb")
        (list "out")
        (list)
        (configure-options)
        (working-directory "@build")
        (list (generated-file "tcc.kaem" tcc-0.9.26-kaem))
        (list)
        (list (copy-tree "mes-src" mes-dir (string-append "build/" mes-dir) "writable")
              (copy-tree "tcc-src" tcc-0.9.26-dir (string-append "build/" tcc-0.9.26-dir) "writable"))))))))

;; TinyCC 0.9.27 (upstream release), compiled by tcc-0.9.26; it rebuilds
;; the Mes C library into its own lib/mes. Script: kaem/tcc-0.9.27.kaem.
(include-text tcc-0.9.27-kaem "kaem/tcc-0.9.27.kaem")
(define tcc-0.9.27
  (declarations
   tcc-0.9.26
   (source "tcc-0.9.27.tar.bz2"
           "de23af78fca90ce32dff2dd45b3432b2334740bb9bb7b05bf60fdbfc396ceb9c"
           (list "https://download.savannah.gnu.org/releases/tinycc/tcc-0.9.27.tar.bz2"
                 "https://files.bootstrapping.world/tcc-0.9.27.tar.bz2")
           "source")
   (package "tcc-0.9.27" ruix-system
     (phase-derivation
      "stage0" "bin/kaem"
      (list (package-input "stage0" "stage0-posix-x86" "out")
            (package-input "mes" "mes-x86" "out")
            (package-input "tcc" "tcc-0.9.26" "out")
            (package-input "spatch" "simple-patch" "out")
            (package-input "lb" "live-bootstrap-source" "out")
            (package-input "mes-src" "mes-source" "out")
            (seed-input "tcc-archive" "tcc-0.9.27.tar.bz2"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "build"
        (list "@input:stage0/bin/kaem" "--verbose" "--strict" "--file" "tcc.kaem")
        (list (environment "PATH" "@output:out/bin:@input:tcc/bin:@input:spatch/bin:@input:stage0/bin")
              (environment "pkg" "tcc-0.9.27")
              (environment "BUILD" "@build")
              (environment "PREFIX" "@output:out")
              (environment "BINDIR" "@output:out/bin")
              (environment "LIBDIR" "@output:out/lib/mes")
              (environment "INCDIR" "@input:mes/include/mes")
              (environment "MES_PKG" mes-dir)
              (environment "TCC_ARCHIVE" "@input:tcc-archive/self")
              (environment "PATCHES" (string-append (live-bootstrap-step "lb" "tcc-0.9.27") "/simple-patches")))
        (list "stage0" "mes" "tcc" "spatch" "lb" "tcc-archive")
        (list "out")
        (list)
        (configure-options)
        (working-directory "@build")
        (list (generated-file "tcc.kaem" tcc-0.9.27-kaem))
        (list)
        (list (copy-tree "mes-src" mes-dir (string-append "build/" mes-dir) "writable"))))))))

;; The Mes C library rebuilt by tcc-0.9.26 (crt objects, libc.a,
;; libgetopt.a, libtcc1.a) is bit-identical to live-bootstrap's x86 build
;; (steps/tcc-0.9.26/tcc-0.9.26.x86.checksums). The compilers themselves
;; embed their store paths, so only the libraries are compared.
(define tcc-0.9.26-answers
  "a6172e528e296086517dde85ec44dbec00cccedf391fe78859be6ed7c23eb6bb  lib/mes/libc.a\n12c07ae103e7e3b390150a79e5c600d88de14e9bb73a066f6342582729ef5a3f  lib/mes/libgetopt.a\n76d280e0733f2c84aad180968167d789a825ac56526bddba4f100d6d74851027  lib/mes/crt1.o\n09d4f9821a2566f7e56381a19259c41bd97f3c5ed83f490705acbfd1139a7736  lib/mes/crti.o\n461ca1494737fab86fe1c1d3addeaf9d0ece413e353abcdea8674db3f700cda3  lib/mes/crtn.o\n136f97c356445ef95c35ae1b6fb2f7a0546e3cf47b45cb4ee79d0a8f29cd04b4  lib/mes/tcc/libtcc1.a\n")
(define tcc-checks
  (declarations
   tcc-0.9.27
   (live-bootstrap-check "tcc-0.9.26-check" "tcc-0.9.26" tcc-0.9.26-answers)))

;; Phase 7 R2, step 2: GNU Mes 0.28 built by the stage0-posix toolchain.
;;
;; Follows live-bootstrap's mes-0.28 step (scheme/lib/live-bootstrap.scm):
;; M2-Planet compiles mes-m2, a Scheme interpreter; mes-m2 regenerates
;; nyacc's parser tables; then MesCC (the C compiler written in Scheme that
;; runs on mes-m2) compiles crt1 and the Mes C libraries used to build
;; TinyCC. The kaem script is scheme/lib/kaem/mes.kaem.
;;
;; Output layout (PREFIX is the store output):
;;   bin/mes-m2, bin/mescc.scm          the interpreter and the MesCC driver
;;   lib/x86_64-mes/, lib/linux/...     crt1.o, libc.a, libc+tcc.a, libmescc.a
;;   include/mes/                       Mes C library headers
;;   share/mes-0.28, share/nyacc-1.00.2 the built source trees: MesCC loads
;;                                      its Scheme modules from them
;;                                      (GUILE_LOAD_PATH, MES_PREFIX)
(import "platform.scm")
(import "stage0-posix.scm")
(import "live-bootstrap.scm")
(include-text mes-kaem "kaem/mes.kaem")

(define mes-version "0.28")
(define mes-dir (string-append "mes-" mes-version))
(define nyacc-dir "nyacc-1.00.2")
(define nyacc-archive "nyacc-1.00.2-lb1.tar.gz")

;; Paths downstream recipes use to run MesCC from a `mes` input.
(define (mes-prefix label) (string-append "@input:" label "/share/" mes-dir))
(define (mes-load-path label)
  (string-append (mes-prefix label) "/mes/module:" (mes-prefix label) "/module:"
                 "@input:" label "/share/" nyacc-dir "/module"))

(define mes-config-h
  "#undef SYSTEM_LIBC\n#define MES_VERSION \"0.28\"\n")

(define mes-source-declarations
  (declarations
   (source (string-append mes-dir ".tar.gz")
           "22d92e0b76d413dacd2eaa6db864093926f111389aa515a447555d4a2ff07842"
           (list (string-append "https://mirrors.kernel.org/gnu/mes/" mes-dir ".tar.gz")
                 (string-append "https://ftp.gnu.org/gnu/mes/" mes-dir ".tar.gz"))
           "source")
   ;; live-bootstrap's nyacc 1.00.2 release with its patches applied.
   (source nyacc-archive
           "708c943f89c972910e9544ee077771acbd0a2c0fc6d33496fe158264ddb65327"
           (list "https://github.com/Googulator/nyacc/releases/download/V1.00.2-lb1/nyacc-1.00.2-lb1.tar.gz"
                 "https://archive.org/download/live-bootstrap-sources/nyacc-1.00.2-lb1.tar.gz"
                 "https://files.bootstrapping.world/nyacc-1.00.2-lb1.tar.gz")
           "source")
   (unpack "mes-source" ruix-system (string-append mes-dir ".tar.gz") "tar.gz")
   (unpack "nyacc-source" ruix-system nyacc-archive "tar.gz")))

(define (mes-for name stage0-name stage0 mes-arch arch-bits)
  (declarations
   stage0
   mes-source-declarations
   (package name ruix-system
     (phase-derivation
      "stage0" "bin/kaem"
      (list (package-input "stage0" stage0-name "out")
            (package-input "mes-src" "mes-source" "out")
            (package-input "nyacc-src" "nyacc-source" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "build"
        (list "@input:stage0/bin/kaem" "--verbose" "--strict" "--file" "mes.kaem")
        (list (environment "PATH" "@output:out/bin:@input:stage0/bin")
              (environment "BUILD" "@build")
              (environment "PREFIX" "@output:out")
              (environment "BINDIR" "@output:out/bin")
              (environment "INCDIR" "@output:out/include/mes")
              (environment "MES_ARCH" mes-arch)
              (environment "ARCH_BITS" arch-bits)
              (environment "MES_PKG" mes-dir)
              (environment "MES_VERSION" mes-version)
              (environment "NYACC_PKG" nyacc-dir)
              (environment "MES_PREFIX" (string-append "@build/" mes-dir))
              (environment "GUILE_LOAD_PATH"
                           (string-append "@build/" mes-dir "/mes/module:@build/" mes-dir
                                          "/module:@build/" nyacc-dir "/module")))
        (list "stage0")
        (list "out")
        (install-files "out"
                       (list mes-dir nyacc-dir)
                       (list (string-append "share/" mes-dir) (string-append "share/" nyacc-dir)))
        (configure-options)
        (working-directory "@build")
        (list (generated-file "mes.kaem" mes-kaem)
              (generated-file "config.h" mes-config-h))
        (list)
        (list (copy-tree "mes-src" mes-dir mes-dir "writable")
              (copy-tree "nyacc-src" nyacc-dir nyacc-dir "writable"))))))))

;; x86_64 Mes: checked against live-bootstrap's amd64 checksums.
(define mes (mes-for "mes" "stage0-posix" stage0-posix "x86_64" "64"))
;; i386 Mes, the start of the R2 C toolchain chain.
(define mes-x86 (mes-for "mes-x86" "stage0-posix-x86" stage0-posix-x86 "x86" "32"))

;; Every Mes binary and library is bit-identical to live-bootstrap's build
;; (steps/mes-0.28/mes-0.28.<arch>.checksums at the pinned commit). Only
;; bin/mescc.scm differs: it embeds the install prefix.
(define mes-x86-answers
  "45bfb48a68621eb91f7869460bc913642adb0dd9202f5e22b95d6fd92722c4c8  bin/mes-m2\n234c264965116a24583dd569050adc766d7cc2da83b1db38085210f26031b70c  lib/x86-mes/crt1.s\n494f184a87175abc485a898c250c3831b2b5dcf5aead46591e00b39d1c5529fc  lib/x86-mes/crt1.o\n8afe05c3e1e8848b6f3e8de751524de5f69818eb8524659827918e3fddde3e1e  lib/x86-mes/x86.M1\n28b254fead40753e9f4f098eeee5013784c42fa366ea47465e45a4eb64d2bae4  lib/x86-mes/libmescc.s\n1eee93e8321c43635c12ce504bf8d0fcffe128e45c5e7f3d7e225387f96b43ce  lib/x86-mes/libc+tcc.s\nb88bf572e56377bf5c7a4f9a82bc81cfad574bcc9235bcf843318c9c2225ad7d  lib/x86-mes/libc.s\n58c2111bb5997d592de58595f6d60e3bfb326fc7edf9811b49f50f837db35293  lib/x86-mes/libmescc.a\n26e1255401eb8313d6cb38eed52d73ebd4429573f1d151d62f15d6b4cdd50145  lib/x86-mes/libc+tcc.a\ncd4469a62040ad19cfc06ad664da9119b271402d215405758a816438ab0a5216  lib/x86-mes/libc.a\n82cac4353375a52efecc6fda1f8b37373988fe41ed197b63d8e906321b105d77  lib/linux/x86-mes/elf32-header.hex2\nf9873d9aab12e70f24d97f8319e17a1e698ca60779ae9a6ab3ede648cd60fc61  lib/linux/x86-mes/elf32-footer-single-main.hex2\n")
(define mes-amd64-answers
  "da49a0d6ea5c4c7b046787818f00c63a0c51301dfb3f987a88388fca52962ae5  bin/mes-m2\nc66de1ba72b8019eee113271638e4e30543aa7d34f45c9cc751346dba0d8817c  lib/x86_64-mes/crt1.s\nd0a80b94228deb99bda15244f0ed3736badd0632c78a3379195ba24a78f68a75  lib/x86_64-mes/crt1.o\nd0f691ad803ed00530297456086e8b820cda4faec3e7dbde767b4558e71a1b47  lib/x86_64-mes/x86_64.M1\n98c873907df1f600223a75e8e4efe4d08674983f75455147f53f539fb0b6f85a  lib/x86_64-mes/libmescc.s\n85a2c793b9aac2004d9587a373199c2853262a108c4706b9b09acb82dc459b8d  lib/x86_64-mes/libc+tcc.s\ne5063914990ec7c8880c1a76937cf615a673029031d8858214b3fb103adaf389  lib/x86_64-mes/libc.s\n17f653ee533be66e5cc9e6034d666d01eb33e74709550efe6eb7c1a4a90f4ecd  lib/x86_64-mes/libmescc.a\n701c351b080015e513fee3ecc279fac738093285e10528309668daf53607f388  lib/x86_64-mes/libc+tcc.a\n4f76015ada1837f9b9e13e129fc321e3e683749e2ec74361294b557c6be36367  lib/x86_64-mes/libc.a\n48c57492e80a99bf16eeba55e242b60b9e759992482b651d1b512f07ddd9a65a  lib/linux/x86_64-mes/elf64-header.hex2\n94c796cb34a6e581491d0cf609e7fad01715c84a17b8b2017178a36568a80e48  lib/linux/x86_64-mes/elf64-footer-single-main.hex2\n")
(define mes-checks
  (declarations
   mes mes-x86
   (live-bootstrap-check "mes-check" "mes" mes-amd64-answers)
   (live-bootstrap-check "mes-x86-check" "mes-x86" mes-x86-answers)))

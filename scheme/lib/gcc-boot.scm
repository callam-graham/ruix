;; Phase 7 R2, step 8: musl rebuilt with the binutils assembler
;; (live-bootstrap's musl pass4), tcc against it (pass5), then GCC 4.0.4
;; (C only), the first GCC, compiled by tcc.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "binutils-boot.scm")

(include-text gcc-4.0.4-sh "bash/gcc-4.0.4.sh")

;; Everything up to binutils, with binutils first.
(define binutils-tools (cons "binutils-2.30" musl-tools-4))

(define gcc-boot
  (declarations
   binutils-boot
   (source "gcc-core-4.0.4.tar.bz2" "e9bf58c761a4f988311aef6b41f12fd5c7e51d09477468fb73826aecc1be32e7"
           (gnu-mirror "gcc/gcc-4.0.4/gcc-core-4.0.4.tar.bz2") "source")
   (unpack "binutils-2.30-source" ruix-system "binutils-2.30.tar.xz" "tar.xz")
   ;; live-bootstrap's pass4 script, unchanged: musl assembled by `as`.
   (live-bootstrap-bash-step
    "musl-1.1.24-as" "musl-1.1.24" "pass4.sh" (list "musl-1.1.24.tar.gz") (list)
    binutils-tools
    (list (environment "LIBDIR" (string-append "@output:out/lib/" musl-triplet))))
   (tcc-musl-step "tcc-0.9.27-musl-as" "tcc-0.9.27-musl" (list "musl-1.1.24") "lib/tcc/libtcc1.a"
                  "musl-1.1.24-as")
   (live-bootstrap-bash-step*
    "gcc-4.0.4-boot" "gcc-4.0.4" "ruix.sh" (list "gcc-core-4.0.4.tar.bz2")
    (list (generated-file "step/ruix.sh" gcc-4.0.4-sh))
    (append (list "tcc-0.9.27-musl-as" "musl-1.1.24-as") binutils-tools)
    (list (environment "TARGET" musl-triplet)
          (environment "LIBDIR" "@output:out/lib")
          (environment "MUSL_INCDIR" "@input:musl-1.1.24-as/include")
          (environment "C_INCLUDE_PATH" "@input:musl-1.1.24-as/include")
          (environment "LIBRARY_PATH" (musl-libdir "musl-1.1.24-as")))
    (list (list "binutils-src" "binutils-2.30-source"))
    (list (declared-file-copy "binutils-src" "binutils-2.30/config.sub" "config.sub")))))

;; Functional check: GCC 4.0.4 compiles and statically links a C program
;; against musl-1.1.24-as with binutils' as/ld; the program runs and its
;; transcript is checked by stage0's sha256sum.
(define gcc-boot-check-program
  "#include <stdio.h>
#include <stdlib.h>
#include <math.h>
struct p { int a; double b; };
int cmp(const void *x, const void *y) { return *(int*)x - *(int*)y; }
int main(void) { int v[5] = {5,3,1,4,2}; qsort(v, 5, sizeof v[0], cmp); long long big = 1LL << 40;
  printf(\"gcc %d.%d.%d sorted %d%d%d%d%d %lld %.3f\\n\", __GNUC__, __GNUC_MINOR__, __GNUC_PATCHLEVEL__, v[0],v[1],v[2],v[3],v[4], big, 1.5*2.0); return 0; }
")
(define gcc-boot-check-answers
  "2f86e83c27751c2010b07688e1f8f9302f40629016e0f99d86e29ca702bd20a2  run.stdout\n")
(define gcc-boot-checks
  (declarations
   gcc-boot
   (package "gcc-4.0.4-boot-check" ruix-system
     (phase-derivation
      "stage0" "bin/sha256sum"
      (list (package-input "stage0" "stage0-posix-x86" "out")
            (package-input "gcc" "gcc-4.0.4-boot" "out")
            (package-input "binutils" "binutils-2.30" "out")
            (package-input "musl" "musl-1.1.24-as" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "compile"
        (list "@input:gcc/bin/gcc" "-O2" "-static" "-o" "hello" "hello.c")
        (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin")
              (environment "C_INCLUDE_PATH" "@input:musl/include")
              (environment "LIBRARY_PATH" (musl-libdir "musl")))
        (list "gcc" "binutils" "musl")
        (list "out")
        (list)
        (configure-options)
        (working-directory "@build")
        (list (generated-file "hello.c" gcc-boot-check-program)
              (generated-file "expected.answers" gcc-boot-check-answers)))
       (build-phase "run" (list "./hello") (list) (list) (list "out")
                    (list) (configure-options) (working-directory "@build"))
       (build-phase
        "verify" (list "@input:stage0/bin/sha256sum" "-c" "expected.answers") (list)
        (list "stage0") (list "out")
        (install-files "out" (list "hello" "run.stdout") (list "bin/hello" "share/transcript"))
        (configure-options)
        (working-directory "@build")))))))

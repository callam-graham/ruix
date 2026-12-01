;; Phase 7 R2, step 9a: findutils, GMP, MPFR and MPC (GCC 4.7's prerequisites), built
;; by GCC 4.0.4 against musl-1.1.24-as. Scripts: scheme/lib/bash/.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "gcc-boot.scm")

(include-text gmp-6.2.1-sh "bash/gmp-6.2.1.sh")
(include-text mpfr-4.1.0-sh "bash/mpfr-4.1.0.sh")
(include-text mpc-1.2.1-sh "bash/mpc-1.2.1.sh")
(include-text findutils-4.2.33-sh "bash/findutils-4.2.33.sh")

;; GCC 4.0.4 first, with the musl it links against.
(define gcc-boot-tools-0 (append (list "gcc-4.0.4-boot" "musl-1.1.24-as") binutils-tools))
;; findutils: libtool needs `find` to merge convenience libraries.
(define gcc-boot-tools (cons "findutils-4.2.33" gcc-boot-tools-0))
(define gcc-boot-env
  (list (environment "TARGET" musl-triplet)
        (environment "LIBDIR" "@output:out/lib")
        (environment "C_INCLUDE_PATH" "@input:musl-1.1.24-as/include")
        (environment "LIBRARY_PATH" (musl-libdir "musl-1.1.24-as"))))

(define (gcc-boot-step name archive script tools env)
  (live-bootstrap-bash-step name name "ruix.sh" (list archive)
                            (list (generated-file "step/ruix.sh" script))
                            tools (append gcc-boot-env env)))

(define gcc-deps
  (declarations
   gcc-boot
   (source "gmp-6.2.1.tar.xz" "fd4829912cddd12f84181c3451cc752be224643e87fac497b69edddadc49b4f2"
           (gnu-mirror "gmp/gmp-6.2.1.tar.xz") "source")
   (source "mpfr-4.1.0.tar.xz" "0c98a3f1732ff6ca4ea690552079da9c597872d30e96ec28414ee23c95558a7f"
           (gnu-mirror "mpfr/mpfr-4.1.0.tar.xz") "source")
   (source "mpc-1.2.1.tar.gz" "17503d2c395dfcf106b622dc142683c1199431d095367c6aacba6eec30340459"
           (gnu-mirror "mpc/mpc-1.2.1.tar.gz") "source")
   (source "findutils-4.2.33.tar.gz" "813cd9405aceec5cfecbe96400d01e90ddad7b512d3034487176ce5258ab0f78"
           (gnu-mirror "findutils/findutils-4.2.33.tar.gz") "source")
   (gcc-boot-step "findutils-4.2.33" "findutils-4.2.33.tar.gz" findutils-4.2.33-sh gcc-boot-tools-0 (list))
   (gcc-boot-step "gmp-6.2.1" "gmp-6.2.1.tar.xz" gmp-6.2.1-sh gcc-boot-tools (list))
   (gcc-boot-step "mpfr-4.1.0" "mpfr-4.1.0.tar.xz" mpfr-4.1.0-sh
                  (cons "gmp-6.2.1" gcc-boot-tools)
                  (list (environment "GMP" "@input:gmp-6.2.1")))
   (gcc-boot-step "mpc-1.2.1" "mpc-1.2.1.tar.gz" mpc-1.2.1-sh
                  (append (list "mpfr-4.1.0" "gmp-6.2.1") gcc-boot-tools)
                  (list (environment "GMP" "@input:gmp-6.2.1")
                        (environment "MPFR" "@input:mpfr-4.1.0")))))

;; Phase 7 R2, step 9b: GCC 4.7.4 with C++, built by GCC 4.0.4
;; (scheme/lib/bash/gcc-4.7.4.sh).
(include-text gcc-4.7.4-sh "bash/gcc-4.7.4.sh")
(define gcc-4.7.4
  (declarations
   gcc-deps
   (source "gcc-4.7.4.tar.bz2" "92e61c6dc3a0a449e62d72a38185fda550168a86702dea07125ebd3ec3996282"
           (gnu-mirror "gcc/gcc-4.7.4/gcc-4.7.4.tar.bz2") "source")
   (live-bootstrap-bash-step*
    "gcc-4.7.4" "gcc-4.7.4" "ruix.sh" (list "gcc-4.7.4.tar.bz2")
    (list (generated-file "step/ruix.sh" gcc-4.7.4-sh))
    (append (list "mpc-1.2.1" "mpfr-4.1.0" "gmp-6.2.1") gcc-boot-tools)
    (append gcc-boot-env
            (list (environment "MUSL_INCDIR" "@input:musl-1.1.24-as/include")
                  (environment "CPLUS_INCLUDE_PATH" "@input:musl-1.1.24-as/include")
                  (environment "GMP" "@input:gmp-6.2.1")
                  (environment "MPFR" "@input:mpfr-4.1.0")
                  (environment "MPC" "@input:mpc-1.2.1")))
    (list (list "binutils-src" "binutils-2.30-source"))
    (list (declared-file-copy "binutils-src" "binutils-2.30/config.sub" "config.sub")))))

;; Functional check: g++ 4.7.4 compiles and statically links a C++ program
;; (strings, containers, algorithms, exceptions, iostreams) against its
;; libstdc++ and musl; the program runs and its transcript is verified.
(define gcc-4.7.4-check-program
  "#include <iostream>
#include <vector>
#include <string>
#include <algorithm>
#include <map>
#include <stdexcept>
int main() {
  std::vector<std::string> v; v.push_back(\"musl\"); v.push_back(\"gcc\"); v.push_back(\"hex0\");
  std::sort(v.begin(), v.end());
  std::map<std::string,int> m; for (size_t i = 0; i < v.size(); ++i) m[v[i]] = i;
  try { throw std::runtime_error(\"caught\"); } catch (const std::exception &e) { std::cout << e.what() << \" \"; }
  for (std::map<std::string,int>::iterator it = m.begin(); it != m.end(); ++it) std::cout << it->first << \"=\" << it->second << \" \";
  std::cout << \"g++ \" << __VERSION__ << std::endl; return 0; }
")
(define gcc-4.7.4-check-answers
  "15c4a0816444dd0e65247e05903e34eb6934b1e52d3b0e8af9e45e4618c4e1e1  run.stdout\n")
(define gcc-4.7.4-checks
  (declarations
   gcc-4.7.4
   (package "gcc-4.7.4-check" ruix-system
     (phase-derivation
      "stage0" "bin/sha256sum"
      (list (package-input "stage0" "stage0-posix-x86" "out")
            (package-input "gcc" "gcc-4.7.4" "out")
            (package-input "binutils" "binutils-2.30" "out")
            (package-input "musl" "musl-1.1.24-as" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "compile"
        (list "@input:gcc/bin/g++" "-O2" "-static" "-o" "hello" "hello.cc")
        (list (environment "PATH" "@input:gcc/bin:@input:binutils/bin")
              (environment "C_INCLUDE_PATH" "@input:musl/include")
              (environment "CPLUS_INCLUDE_PATH" "@input:musl/include")
              (environment "LIBRARY_PATH" (musl-libdir "musl")))
        (list "gcc" "binutils" "musl")
        (list "out")
        (list)
        (configure-options)
        (working-directory "@build")
        (list (generated-file "hello.cc" gcc-4.7.4-check-program)
              (generated-file "expected.answers" gcc-4.7.4-check-answers)))
       (build-phase "run" (list "./hello") (list) (list) (list "out")
                    (list) (configure-options) (working-directory "@build"))
       (build-phase
        "verify" (list "@input:stage0/bin/sha256sum" "-c" "expected.answers") (list)
        (list "stage0") (list "out")
        (install-files "out" (list "hello" "run.stdout") (list "bin/hello" "share/transcript"))
        (configure-options)
        (working-directory "@build")))))))

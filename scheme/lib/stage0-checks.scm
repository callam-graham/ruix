;; Functional test derivation for the stage0-posix toolchain: compile a C
;; program with the freshly built M2-Mesoplanet (which drives M2-Planet, M1,
;; blood-elf and hex2), run it, and check its output with the freshly built
;; sha256sum. The derivation only succeeds if every step does; its output is
;; the compiled program and the transcript, so the check is cached like any
;; other build and reruns whenever the toolchain changes.
(import "platform.scm")
(import "stage0-posix.scm")

(define stage0-check-program
  "#include <stdio.h>
int main() {
\tfputs(\"Hello from M2-Planet\\n\", stdout);
\treturn 0;
}
")
;; sha256 of "Hello from M2-Planet\n", the expected transcript.
(define stage0-check-answers
  "d6f19db6929ad0bd53264b070fd13696d991ff24205903102d8c382748a0fc4c  run.stdout\n")

(define (stage0-tool tool) (string-append "@input:stage0/bin/" tool))

(define stage0-check
  (declarations
   stage0-posix
   (package "stage0-posix-check" ruix-system
     (phase-derivation
      "stage0" "bin/kaem"
      (list (package-input "stage0" "stage0-posix" "out")
            (package-input "source" "stage0-posix-source" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "compile"
        (list (stage0-tool "M2-Mesoplanet") "--operating-system" "Linux" "--architecture" "amd64"
              "-f" "hello.c" "-o" "hello")
        (list (environment "M2LIBC_PATH" (string-append "@input:source/" stage0-posix-dir "/M2libc"))
              (environment "PATH" "@input:stage0/bin"))
        (list "stage0" "source")
        (list "out")
        (list)
        (configure-options)
        (working-directory "@build")
        (list (generated-file "hello.c" stage0-check-program)
              (generated-file "expected.answers" stage0-check-answers)))
       (build-phase "run" (list "./hello") (list) (list) (list "out")
                    (list) (configure-options) (working-directory "@build"))
       (build-phase
        "verify" (list (stage0-tool "sha256sum") "-c" "expected.answers") (list)
        (list "stage0") (list "out")
        (install-files "out" (list "hello" "run.stdout") (list "bin/hello" "share/transcript"))
        (configure-options)
        (working-directory "@build")))))))

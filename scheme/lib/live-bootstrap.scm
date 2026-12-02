;; live-bootstrap (https://github.com/fosslinux/live-bootstrap), the
;; reference for the R2 source chain. The repository has no releases, so one
;; commit's GitHub source archive is pinned by hash. ruix takes the small
;; helper sources and patch files its steps need from it (simple-patch,
;; patches/, simple-patches/); the build scripts are adapted into
;; scheme/lib/kaem/ and later scripts, with the changes noted in each.
;;
;; Its per-step checksum files (steps/<pkg>/<pkg>.<arch>.checksums) are
;; independent builds of the same sources: ruix check derivations compare
;; against them where the installed bytes do not embed the install prefix.
(import "platform.scm")
(import "stage0-posix.scm")

(define live-bootstrap-commit "a49273cbb5c381b851198bc1e53c294702f4f7c9")
(define live-bootstrap-dir (string-append "live-bootstrap-" live-bootstrap-commit))
(define live-bootstrap-archive (string-append live-bootstrap-dir ".tar.gz"))
;; Path of a live-bootstrap step directory inside an input labelled `label`.
(define (live-bootstrap-step label step)
  (string-append "@input:" label "/" live-bootstrap-dir "/steps/" step))

(define live-bootstrap-source
  (declarations
   (source live-bootstrap-archive
           "41fa652f54b70367d70a00e868ab20d2e5de84e94c0eeeee73537b189b93fa8c"
           (list (string-append "https://github.com/fosslinux/live-bootstrap/archive/"
                                live-bootstrap-commit ".tar.gz"))
           "source")
   (unpack "live-bootstrap-source" ruix-system live-bootstrap-archive "tar.gz")))

;; live-bootstrap's simple-patch: replaces one exact block of text in a file
;; (before/after pattern files). Written in M2 C, built by M2-Mesoplanet.
(define simple-patch
  (declarations
   stage0-posix-x86
   live-bootstrap-source
   (package "simple-patch" ruix-system
     (phase-derivation
      "stage0" "bin/M2-Mesoplanet"
      (list (package-input "stage0" "stage0-posix-x86" "out")
            (package-input "stage0-src" "stage0-posix-source" "out")
            (package-input "lb" "live-bootstrap-source" "out"))
      (list (ordinary-output "out"))
      (list
       (build-phase
        "build"
        (list "@input:stage0/bin/M2-Mesoplanet" "--architecture" "x86"
              "-f" "src/simple-patch.c" "-o" "@build/simple-patch")
        (list (environment "PATH" "@input:stage0/bin")
              (environment "M2LIBC_PATH" (string-append "@input:stage0-src/" stage0-posix-dir "/M2libc")))
        (list "stage0" "stage0-src" "lb")
        (list "out")
        (install-files "out" (list "simple-patch") (list "bin/simple-patch"))
        (configure-options)
        (working-directory (live-bootstrap-step "lb" "simple-patch-1.0"))))))))

;; A check derivation: `sha256sum -c` (stage0-posix's) inside the output of
;; package `pkg`, against `answers`, lines of "<sha256>  <relative path>"
;; copied from live-bootstrap's checksum file for the same step and
;; architecture. It fails unless every listed file is bit-identical to
;; live-bootstrap's independent build; its output keeps the answers.
(define (live-bootstrap-check name pkg answers)
  (package name ruix-system
    (phase-derivation
     "stage0" "bin/sha256sum"
     (list (package-input "stage0" "stage0-posix-x86" "out")
           (package-input "pkg" pkg "out"))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "verify"
       (list "@input:stage0/bin/sha256sum" "-c" "@build/answers")
       (list)
       (list "stage0" "pkg")
       (list "out")
       (install-files "out" (list "answers" "verify.stdout") (list "share/answers" "share/transcript"))
       (configure-options)
       (working-directory "@input:pkg")
       (list (generated-file "answers" answers)))))))

;; One live-bootstrap step run by kaem, as in its pass1.kaem scripts.
;;
;; The step's directory (mk/, files/, patches/) is copied writable to
;; @build/step and kaem runs `script` from there, so the script's relative
;; paths (../../mk/main.mk, ../../patches/...) work unchanged. DISTFILES is
;; @build/distfiles, holding a link to each pinned archive in `archives`
;; (source names, matching live-bootstrap's distfile names). PREFIX is this
;; package's output; BINDIR is its bin/. `tools` are package names whose bin/
;; directories go on PATH, first match first, after this output's own bin/
;; and before stage0-posix-x86's. `env` adds further variables.
(define (live-bootstrap-kaem-step name step archives script tools env)
  (package name ruix-system
    (phase-derivation
     "stage0" "bin/kaem"
     (append (list (package-input "stage0" "stage0-posix-x86" "out")
                   (package-input "lb" "live-bootstrap-source" "out"))
             (map (lambda (tool) (package-input tool tool "out")) tools)
             (map (lambda (archive) (seed-input archive archive)) archives))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "build"
       (list "@input:stage0/bin/kaem" "--verbose" "--strict" "--file" "../build.kaem")
       (append
        (list (environment "PATH"
                           (string-join
                            (append (list "@output:out/bin")
                                    (map (lambda (tool) (string-append "@input:" tool "/bin")) tools)
                                    (list "@input:stage0/bin"))
                            ":"))
              (environment "pkg" step)
              (environment "ARCH" "x86")
              (environment "PREFIX" "@output:out")
              (environment "BINDIR" "@output:out/bin")
              (environment "DISTFILES" "@build/distfiles"))
        env)
       (append (list "stage0" "lb") tools archives)
       (list "out")
       (list)
       (configure-options)
       (working-directory "@build/step")
       (list (generated-file "build.kaem" script))
       (list)
       (append (list (copy-tree "lb" (string-append live-bootstrap-dir "/steps/" step) "step" "writable")
                     (mkdir "distfiles"))
               (map (lambda (archive)
                      (symlink (string-append "@input:" archive) (string-append "distfiles/" archive)))
                    archives)))))))

;; One live-bootstrap bash-era step (steps/<step>/passN.sh), run by
;; scheme/lib/bash/build.sh under the bash in `bash-pkg`, which sources the
;; pinned helpers.sh. Like live-bootstrap-kaem-step, the step directory is
;; copied writable to @build/step and DISTFILES links `archives`; `files` is
;; a list of generated files written into the build tree after the copy
;; (paths relative to @build, e.g. "step/pass1.sh" to replace a pass script
;; with a ruix-adapted one). PREFIX is this output; `tools` go on PATH and
;; must include bash-2.05b, which is also mounted as /bin/sh.
(include-text live-bootstrap-build-sh "bash/build.sh")
(define (live-bootstrap-bash-step name step script archives files tools env)
  (live-bootstrap-bash-step* name step script archives files tools env (list) (list)))
;; The same, with `inputs` (further package inputs, as label/package
;; pairs: (list label package)) and `operations` (staging operations run
;; after the step directory is copied, e.g. copying a file from an input).
;; A `step` of "" is a step live-bootstrap does not have: @build/step starts
;; empty and `pkg` is the package name.
(define (live-bootstrap-bash-step* name step script archives files tools env inputs operations)
  (live-bootstrap-bash-step** name step script archives files tools env inputs operations (list)))
;; The same, with further runtime `mounts` besides bash as /bin/sh.
(define (live-bootstrap-bash-step** name step script archives files tools env inputs operations mounts)
  (live-bootstrap-shell-step "bash-2.05b" name step script archives files tools env inputs operations mounts))
;; The same, run by (and with /bin/sh from) the bash in package `shell`,
;; which must be in `tools`.
(define (live-bootstrap-shell-step shell name step script archives files tools env inputs operations mounts)
  (package name ruix-system
    (phase-derivation-with-mounts
     "stage0" "bin/kaem"
     (append (list (package-input "stage0" "stage0-posix-x86" "out")
                   (package-input "lb" "live-bootstrap-source" "out"))
             (map (lambda (tool) (package-input tool tool "out")) tools)
             (map (lambda (archive) (seed-input archive archive)) archives)
             (map (lambda (input) (package-input (car input) (cadr input) "out")) inputs))
     (list (ordinary-output "out"))
     (list
      (build-phase
       "build"
       (list (string-append "@input:" shell "/bin/bash") "../build.sh")
       (append
        (list (environment "PATH"
                           (string-join
                            (append (list "@output:out/bin")
                                    (map (lambda (tool) (string-append "@input:" tool "/bin")) tools)
                                    (list "@input:stage0/bin"))
                            ":"))
              (environment "STEPS" (string-append "@input:lb/" live-bootstrap-dir "/steps"))
              (environment "SCRIPT" script)
              (environment "pkg" (if (equal? step "") name step))
              (environment "ARCH" "x86")
              (environment "MAKEJOBS" "-j1")
              (environment "PREFIX" "@output:out")
              (environment "BINDIR" "@output:out/bin")
              (environment "DISTFILES" "@build/distfiles"))
        env)
       (append (list "stage0" "lb") tools archives)
       (list "out")
       (list)
       (configure-options)
       (working-directory "@build/step")
       (cons (generated-file "build.sh" live-bootstrap-build-sh) files)
       (list)
       (append (list (if (equal? step "")
                         (mkdir "step")
                         (copy-tree "lb" (string-append live-bootstrap-dir "/steps/" step) "step" "writable"))
                     (mkdir "distfiles"))
               (map (lambda (archive)
                      (symlink (string-append "@input:" archive) (string-append "distfiles/" archive)))
                    archives)
               operations)))
     ;; Scripts (configure and friends) start with #!/bin/sh.
     (cons (runtime-mount "/bin/sh" shell "bin/bash") mounts))))

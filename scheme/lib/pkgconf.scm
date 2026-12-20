;; pkgconf (Phase 27), installed as pkg-config as well: Meson and Autoconf
;; find libraries through it. A C package that lists it among its build
;; inputs gets PKG_CONFIG_PATH for the other inputs (build-system.scm,
;; pkgconf-package-name).
;;
;; The archive is pkgconf's release as its distribution site served it
;; (2026-12-19).
(import "build-system.scm")

(define pkgconf
  (gnu-package pkgconf-package-name "pkgconf-3.0.11.tar.xz"
               "d0cd841bc8e55b9da888106c00dc256d05b7d1d8e5a46f4be4eb4c5125bd2dc4"
               (list "https://distfiles.ariadne.space/pkgconf/pkgconf-3.0.11.tar.xz")
               (configure-flags "--disable-static")
               (post-install-commands "ln -s pkgconf \"${PREFIX}/bin/pkg-config\"")))

;; `names` with everything their .pc files require (in `table`, a list
;; of (package required ...)), and pkgconf: the build inputs of a
;; package using them through pkg-config.
(define (pkg-config-inputs table names)
  (define (requires name rest)
    (cond ((null? rest) (list))
          ((equal? (car (car rest)) name) (cdr (car rest)))
          (else (requires name (cdr rest)))))
  (let loop ((todo names) (seen (list)))
    (cond ((null? todo) (cons pkgconf-package-name (reverse seen)))
          ((member (car todo) seen) (loop (cdr todo) seen))
          (else (loop (append (requires (car todo) table) (cdr todo))
                      (cons (car todo) seen))))))

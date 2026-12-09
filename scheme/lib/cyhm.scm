;; can-you-hear-me (cyhm): self-hosted dictation, from
;; github.com/callam-graham/can-you-hear-me. `cyhm serve` is its HTTP API,
;; which a homelab runs as a service for other devices.
;;
;; Built like ruix's own Rust packages (ruix-self.scm, uutils.scm): the
;; source-built rustc and cargo 1.98.1, the source a pinned commit's GitHub
;; archive, every crate pinned by its crates.io checksum (cyhm-crates.scm,
;; from `ruix import crates`). Move the commit, its hash and cyhm-crates.scm
;; together, after `ruix lint --cve --cargo-lock <its Cargo.lock>`.
(import "system-x86_64.scm")
(import "rust-bootstrap.scm")
(import "ruix-self.scm")
(import "cyhm-crates.scm")

(include-text cyhm-only-sh "bash/cyhm.sh")
(define cyhm-sh (string-append cargo-musl-sh cyhm-only-sh))

(define cyhm-commit "fe5dd189e8aebaa4e3c24b0476dc274d1cbc484c")
(define cyhm-archive (string-append "can-you-hear-me-" cyhm-commit ".tar.gz"))

(define cyhm
  (declarations
   (source cyhm-archive "5600d2c999ef143074d6755b2ee7891d6460b82862846d4942a2b7375e083f1b"
           (list (string-append "https://github.com/callam-graham/can-you-hear-me/archive/"
                                cyhm-commit ".tar.gz"))
           "source")
   (apply declarations (map crate-source cyhm-crates))
   (system-step "cyhm-1.0.0" cyhm-sh
                (cons cyhm-archive (map crate-file cyhm-crates)) "" "" (list)
                (list system-musl "rustc-1.98.1" "gcc-13.4.0-shared")
                (list (environment "COMMIT" cyhm-commit)
                      (environment "RUST" "@input:rustc-1.98.1")
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)))

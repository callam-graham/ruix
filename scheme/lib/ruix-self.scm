;; Phase 7 R5: ruix built by the source-built Rust. The `ruix` command and
;; `steelman` (the PID 1 supervisor) are built from a pinned ruix commit (its GitHub archive) with
;; rustc and cargo 1.98.1 (R4); every crate is a pinned crates.io archive
;; (ruix-crates.scm, generated from that commit's Cargo.lock). Like Guix's
;; own package, the pinned commit trails the recipes: update it, its hash
;; and ruix-crates.scm together. Bubblewrap (the build sandbox) is built
;; statically with libcap.
(import "system-x86_64.scm")
(import "rust-bootstrap.scm")
(import "ruix-crates.scm")

(include-text cargo-musl-sh "bash/cargo-musl.sh")
(include-text ruix-self-only-sh "bash/ruix-self.sh")
(include-text sized-chunks-fix "bash/sized-chunks-0.6.5.patch")
(define ruix-self-sh (string-append cargo-musl-sh "
patch_chunks() {
  patch -d \"$vendor/sized-chunks-0.6.5\" -p1 <<'PATCH'
" sized-chunks-fix "
PATCH
}
" ruix-self-only-sh))
(include-text libcap-2.78-sh "bash/libcap-2.78.sh")
(include-text bubblewrap-0.13.1-sh "bash/bubblewrap-0.13.1.sh")

(define ruix-self-commit "e9b7efd77afd1efa8084fd88b500c44c11674b30")
(define ruix-self-archive (string-append "ruix-" ruix-self-commit ".tar.gz"))
(define (crate-file crate) (string-append (car crate) "-" (cadr crate) ".crate"))
(define (crate-source crate)
  (source (crate-file crate) (caddr crate)
          (list (string-append "https://static.crates.io/crates/" (car crate) "/"
                               (crate-file crate)))
          "source"))

(define ruix-self
  (declarations
   (source ruix-self-archive "be2b33862b403a97d89944c2adeba5bfc17396a01b6c7ee97991c49ee2c9414e"
           (list (string-append "https://github.com/callam-graham/ruix/archive/" ruix-self-commit ".tar.gz"))
           "source")
   (apply declarations (map crate-source ruix-crates))
   (system-step "ruix" ruix-self-sh
                (cons ruix-self-archive (map crate-file ruix-crates)) "" "" (list)
                (list system-musl "rustc-1.98.1" "gcc-13.4.0-shared")
                (list (environment "COMMIT" ruix-self-commit)
                      (environment "RUST" "@input:rustc-1.98.1")
                      (environment "GCC" "@input:gcc-13.4.0-shared")
                      (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   ;; libcap's hash is the one kernel.org publishes; Bubblewrap's is the
   ;; GitHub release asset's.
   (source "libcap-2.78.tar.xz" "0d621e562fd932ccf67b9660fb018e468a683d7b827541df27813228c996bb11"
           (list "https://cdn.kernel.org/pub/linux/libs/security/linux-privs/libcap2/libcap-2.78.tar.xz")
           "source")
   (source "bubblewrap-0.13.1.tar.xz" "0e85c8702248b8dd64144f594147553650cdd0e4c951690345faace79c217c4d"
           (list "https://github.com/containers/bubblewrap/releases/download/v0.13.1/bubblewrap-0.13.1.tar.xz")
           "source")
   (system-step "libcap-2.78" libcap-2.78-sh (list "libcap-2.78.tar.xz") "" "" (list)
                (list system-musl) (list (environment "MUSL" (string-append "@input:" system-musl)))
                system-musl-mounts)
   (system-step "bubblewrap-0.13.1" bubblewrap-0.13.1-sh (list "bubblewrap-0.13.1.tar.xz") "" "" (list)
                (list system-musl "libcap-2.78")
                (list (environment "MUSL" (string-append "@input:" system-musl))
                      (environment "LIBCAP" "@input:libcap-2.78"))
                (list))))

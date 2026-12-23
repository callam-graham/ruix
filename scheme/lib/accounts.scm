;; Programs people change accounts with (Phase 28), in Rust: `passwd` from
;; shadow-rs and `su` from sudo-rs, in place of BusyBox's. Both check
;; passwords through Linux-PAM (session.scm), so they are linked against
;; glibc. They need root's rights and are run from /run/privileged/bin:
;; account-programs-service-type (scheme/lib/services/accounts.scm).
(import "session.scm")
(import "rust-glibc.scm")
(import "shadow-rs-crates.scm")
(import "sudo-rs-crates.scm")

(define shadow-rs-package "shadow-rs-0.6.0")
(define sudo-rs-package "sudo-rs-0.2.16")

(define accounts
  (declarations
   session
   (security-identity shadow-rs-package "cpe:2.3:a:uutils:shadow:0.6.0")
   (security-identity sudo-rs-package "cpe:2.3:a:trifectatech:sudo:0.2.16")
   ;; Only passwd: ruix's accounts are declared, not made with useradd.
   (cargo-package shadow-rs-package "shadow-rs-0.6.0.tar.gz"
                  "8f7946cc4ee0709d0946a8f5dea65c4b691b214ee2d5bf5d02822153d13787fc"
                  (list "https://github.com/uutils/shadow/archive/refs/tags/0.6.0.tar.gz")
                  shadow-rs-crates
                  (source-directory "shadow-0.6.0")
                  (link-against-glibc)
                  (build-inputs linux-pam-package libxcrypt-package)
                  (cargo-packages "uu_passwd" "uu_shadow_core")
                  (cargo-flags "--features" "uu_passwd/pam")
                  (cargo-test-flags "--lib" "--bins" "--"
                                    ;; They give files to another account.
                                    "--skip" "test_atomic_write_preserves_mode_owner_and_group"
                                    "--skip" "skel::tests::test_copy_")
                  (cargo-install-paths "src/uu/passwd"))
   ;; Only su: with one person's machine and SSH keys, ruix has no sudo
   ;; rules to keep.
   (cargo-package sudo-rs-package "sudo-rs-0.2.16.tar.gz"
                  "e83946d99e36bfa08e3dadd011686b680b2b2be8c820c67b799c9b52f53e3e4d"
                  (list "https://github.com/trifectatechfoundation/sudo-rs/archive/refs/tags/v0.2.16.tar.gz")
                  sudo-rs-crates
                  (link-against-glibc)
                  (build-inputs linux-pam-package libxcrypt-package)
                  (cargo-flags "--bin" "su")
                  (without-tests "they need accounts and set-user-ID programs, which builds do not have"))))

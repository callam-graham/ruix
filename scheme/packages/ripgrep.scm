;; ripgrep, the worked example of cargo-package (build-system.scm): a Rust
;; program, built by the source-built rustc and cargo 1.98.1, statically
;; linked against musl; its tests (cargo test) run in the build.
;;   ruix build scheme/packages/ripgrep.scm --store DIR
;; The source is GitHub's archive of the 16.0.0 tag. Its crates are pinned
;; in scheme/lib/ripgrep-crates.scm (`ruix import crates`), from the
;; Cargo.lock with serde_json moved to 1.0.157 for RUSTSEC-2026-0649,
;; -0650 and -0659 (`ruix lint --cve --cargo-lock`); the patch makes the
;; same change to the lock file the build uses.
(import "../lib/build-system.scm")
(import "../lib/ripgrep-crates.scm")

(include-text ripgrep-serde-json-patch "patches/ripgrep-16.0.0-serde_json.patch")

(define ripgrep
  (cargo-package "ripgrep-16.0.0" "ripgrep-16.0.0.tar.gz"
                 "17e7a1a0db80ed9618a0963c7ae4aecb8fce25c70cf7ebed514daf2b38a0d153"
                 (list "https://github.com/BurntSushi/ripgrep/archive/refs/tags/16.0.0.tar.gz")
                 ripgrep-crates
                 (patches ripgrep-serde-json-patch)))

(module ripgrep
        (root "ripgrep-16.0.0" "out"))

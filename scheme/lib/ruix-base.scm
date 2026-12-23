;; ruix's own programs for running systems (Phase 28), in place of parts of
;; BusyBox: ruix-net (interfaces, addresses, routes, DHCP; crates/net) and
;; ruix-devices (kernel modules and devices added later; crates/devices;
;; also as bin/modprobe, which the kernel runs). Built with cargo-package
;; from a pinned ruix commit (GitHub's archive), statically linked against
;; musl, their tests run in the build. The commit trails the recipes:
;; update it, its hash and ruix-base-crates.scm (`ruix import crates`)
;; together, as with ruix-web.scm.
;; Service types: scheme/lib/services/base.scm, network.scm, hardware.scm.
(import "build-system.scm")
(import "ruix-base-crates.scm")

(define ruix-base-package "ruix-base-0.1.0")
(define ruix-base-commit "3d6fd8a6a6b20d8b035ce1bf99bd42c93d35c20b")

(define ruix-base
  (declarations
   ;; Its own name: a system may hold ruix-wasm from the same commit.
   (cargo-package ruix-base-package (string-append "ruix-base-" ruix-base-commit ".tar.gz")
                  "67478d34bb6bfabecac46a515e121a02aa33628481f9b2f8f303d975caeb6b9a"
                  (list (string-append "https://github.com/callam-graham/ruix/archive/"
                                       ruix-base-commit ".tar.gz"))
                  ruix-base-crates
                  (source-directory (string-append "ruix-" ruix-base-commit))
                  ;; The repository's records name store paths, which an
                  ;; unpacked source tree in the store may not.
                  (unpack-in-build)
                  (cargo-packages "ruix-net" "ruix-devices")
                  ;; crates/net/tests needs network namespaces, which builds may
                  ;; not make: ruix's own CI runs it.
                  (cargo-test-flags "--lib" "--bins")
                  (cargo-install-paths "crates/net" "crates/devices")
                  (post-install-commands "ln -s ruix-devices \"${PREFIX}/bin/modprobe\""))
   (security-identity ruix-base-package "cpe:2.3:a:ruix:ruix-base:0.1.0")))

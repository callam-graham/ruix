;; Network security packages (Phase 24): the nftables firewall, WireGuard's
;; tools and Rosenpass, the post-quantum key exchange for WireGuard.
;; Service types: scheme/lib/services/network.scm.
;;
;; - libmnl, libnftnl and nftables (nft), against glibc. Their configure
;;   scripts ask pkg-config for libmnl and libnftnl; ruix has no pkg-config,
;;   so the flags are given (Autoconf's PKG_CHECK_MODULES takes them as they
;;   are). nft uses mini-gmp and has no interactive CLI. nftables' test
;;   suites need root and the running kernel's nf_tables (Guix does not run
;;   them either); the Phase 24 gate runs nft on the server kernel instead.
;; - wireguard-tools: `wg` (no wg-quick, which needs Bash and iproute2:
;;   wireguard-service-type creates interfaces with BusyBox's `ip`).
;; - libsodium, static against musl, for Rosenpass.
;; - Rosenpass 0.2.3 (`rosenpass`): cargo-package, static against musl.
;;   Classic McEliece 460896 and Kyber-512 come from liboqs 0.8.0, inside
;;   the oqs-sys crate, built by CMake; bash/oqs-sys-0.8.0-ruix.patch
;;   replaces its bindgen step (bindgen needs libclang, which ruix lacks)
;;   with declarations of the functions Rosenpass calls, each constant
;;   checked against the liboqs headers, and fixes KyberSlash (divisions of
;;   secret values by q in Kyber's reference compression, timing leaks) as
;;   pq-crystals did. Its crates (rosenpass-crates.scm) are pinned from the
;;   release's Cargo.lock with bash/rosenpass-0.2.3-advisories.patch;
;;   check with
;;     ruix lint --cve --cargo-lock <patched Cargo.lock> --baseline security/rosenpass-advisories.txt
;;
;; Signatures checked on 2026-12-17: libmnl, libnftnl and nftables by the
;; Netfilter Core Team's keys (37D964ACC04981C75500FB9BD55D978A8A1420E4,
;; 8C5F7146A1757A65E2422A94D70D1A666ACF2B21); wireguard-tools' GitHub
;; archive is the tar its maintainer signed on git.zx2c4.com (key
;; AB9942E6D4A4CFC3412620A749FC7012A5DE03AE); libsodium by its minisign key
;; RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3. Rosenpass
;; publishes no signatures: its tag's GitHub archive, as downloaded.
(import "build-system.scm")
(import "python-cmake.scm")
(import "rosenpass-crates.scm")

(include-text rosenpass-advisories-patch "bash/rosenpass-0.2.3-advisories.patch")
(include-text oqs-sys-ruix-patch "bash/oqs-sys-0.8.0-ruix.patch")

(define libmnl-package "libmnl-1.0.5")
(define libnftnl-package "libnftnl-1.3.2")
(define nftables-package "nftables-1.1.7")
(define wireguard-tools-package "wireguard-tools-1.0.20260223")
(define libsodium-package "libsodium-1.0.22")
(define rosenpass-package "rosenpass-0.2.3")

(define (%pkg-flags prefix package library)
  (list (environment (string-append prefix "_CFLAGS") (string-append "-I@input:" package "/include"))
        (environment (string-append prefix "_LIBS")
                     (string-append "-L@input:" package "/lib -l" library))))

(define network-security
  (declarations
   python-cmake
   (security-identity nftables-package "cpe:2.3:a:netfilter:nftables:1.1.7")
   (security-identity libnftnl-package "cpe:2.3:a:netfilter:libnftnl:1.3.2")
   (security-identity libsodium-package "cpe:2.3:a:libsodium_project:libsodium:1.0.22")
   (gnu-package libmnl-package "libmnl-1.0.5.tar.bz2"
                "274b9b919ef3152bfb3da3a13c950dd60d6e2bcd54230ffeca298d03b40d0525"
                (list "https://www.netfilter.org/pub/libmnl/libmnl-1.0.5.tar.bz2")
                (configure-flags "--disable-static"))
   (gnu-package libnftnl-package "libnftnl-1.3.2.tar.xz"
                "c97abc3409f8fa396b4462b2bb7f147a3a47a4ddc97cfa0b2f18890c9cfde8b0"
                (list "https://www.netfilter.org/pub/libnftnl/libnftnl-1.3.2.tar.xz")
                (configure-flags "--disable-static")
                (build-inputs libmnl-package)
                (apply build-environment (%pkg-flags "LIBMNL" libmnl-package "mnl")))
   (gnu-package nftables-package "nftables-1.1.7.tar.xz"
                "a6fbf060d8d4fff001517a2b94f356bb4366bfbf0ba366366f9d27cc38caa58f"
                (list "https://www.netfilter.org/pub/nftables/nftables-1.1.7.tar.xz")
                (configure-flags "--disable-static" "--with-mini-gmp" "--without-cli"
                                 "--disable-man-doc" "--without-json" "--without-xtables")
                (build-inputs libmnl-package libnftnl-package)
                (apply build-environment
                       (append (%pkg-flags "LIBMNL" libmnl-package "mnl")
                               (%pkg-flags "LIBNFTNL" libnftnl-package "nftnl")))
                ;; The linker is configured as a cross linker, so it finds the
                ;; libraries libnftables.so needs (linking nft) only by -rpath-link.
                (prepare-commands
                 (string-append "export LDFLAGS=\"${LDFLAGS} -Wl,-rpath-link,@input:" libmnl-package
                                "/lib -Wl,-rpath-link,@input:" libnftnl-package "/lib\""))
                (without-tests "its suites need root and the running kernel's nf_tables (the Phase 24 gate runs nft on the server kernel)"))
   (gnu-package wireguard-tools-package "wireguard-tools-1.0.20260223.tar.gz"
                "859f8af03702db5e5c43f8ece77f5ebef40a2f4627c3e03997a031d4940ea9bc"
                (list "https://github.com/WireGuard/wireguard-tools/archive/refs/tags/v1.0.20260223.tar.gz")
                (configure-command "cd src")
                (make-flags "PREFIX=@output:out" "WITH_WGQUICK=no" "WITH_BASHCOMPLETION=no"
                            "WITH_SYSTEMDUNITS=no" "CC=x86_64-unknown-linux-gnu-gcc")
                (without-tests "it has none (its check target runs the clang static analyzer)"))
   (gnu-package libsodium-package "libsodium-1.0.22.tar.gz"
                "adbdd8f16149e81ac6078a03aca6fc03b592b89ef7b5ed83841c086191be3349"
                (list "https://download.libsodium.org/libsodium/releases/libsodium-1.0.22.tar.gz"
                      "https://github.com/jedisct1/libsodium/releases/download/1.0.22-RELEASE/libsodium-1.0.22.tar.gz")
                (static-musl)
                (configure-flags "--disable-shared"))
   (cargo-package rosenpass-package "rosenpass-0.2.3.tar.gz"
                  "6f6972b516a6b86f6a37f5772f817e266181efa95c684dc99c8088dedc78fb5d"
                  (list "https://github.com/rosenpass/rosenpass/archive/refs/tags/v0.2.3.tar.gz")
                  rosenpass-crates
                  (patches rosenpass-advisories-patch)
                  (crate-patches oqs-sys-ruix-patch)
                  ;; CMake builds liboqs; libsodium-sys-stable finds libsodium
                  ;; through pkg-config, answered here by a script.
                  (build-inputs "cmake-3.31.10" libsodium-package)
                  (build-environment
                   (environment "SODIUM" (string-append "@input:" libsodium-package))
                   (environment "PKG_CONFIG_ALLOW_CROSS" "1"))
                  (prepare-commands
                   "mkdir -p \"${base_dir}/../pkg-config\"
printf '#!/bin/sh\\ncase \" $* \" in *\" --modversion \"*) echo 1.0.22 ;; *) echo \"-L%s/lib -lsodium -I%s/include\" ;; esac\\n' \"${SODIUM}\" \"${SODIUM}\" > \"${base_dir}/../pkg-config/pkg-config\"
chmod 755 \"${base_dir}/../pkg-config/pkg-config\"
export PKG_CONFIG=\"${base_dir}/../pkg-config/pkg-config\"")
                  ;; Not the doc tests: R4's Rust has no rustdoc.
                  (cargo-test-flags "--lib" "--bins" "--tests")
                  (cargo-install-paths "rosenpass"))))

;; Common C libraries built against glibc (Phase 21), for Python and the
;; packages after it. Where the static bootstrap already has a package of
;; the same name and version (zlib-1.4, xz-5.8.5, bzip2-1.0.8,
;; openssl-3.5.10, R2.12 and its tools), the glibc build is named with
;; -gnu, as gcc-13.4.0-gnu is, and declares the same pinned source.
;;
;; SQLite's archive matched the SHA3-256 sqlite.org publishes; libffi
;; publishes no checksum (hashed as GitHub served it, 2026-12-11).
(import "build-system.scm")
(import "kaem-tools.scm")

(define zlib-gnu
  (gnu-package "zlib-1.4-gnu" "zlib-1.4.tar.xz"
               "4f11c512053d7bab8d9e9b89bde3575add3e4c50a383b42ef6cb837035fc5a7c"
               (list "https://zlib.net/zlib-1.4.tar.xz"
                     "https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz"
                     "https://sources.buildroot.net/libzlib/zlib-1.4.tar.xz")
               (source-directory "zlib-1.4")
               ;; zlib's own configure script, not Autoconf's.
               (configure-command "./configure --prefix=\"${PREFIX}\"")
               (test-target "test")))

(define xz-gnu
  (gnu-package "xz-5.8.5-gnu" "xz-5.8.5.tar.gz"
               "7393bd41ebac79c9817547f27b599a55db5574978f5902453f5a9e6665fec789"
               (list "https://github.com/tukaani-project/xz/releases/download/v5.8.5/xz-5.8.5.tar.gz")
               (source-directory "xz-5.8.5")))

;; bzip2 has a Makefile only: libbz2.a, position-independent so Python's
;; _bz2 module can link it.
(define bzip2-gnu
  (gnu-package "bzip2-1.0.8-gnu" "bzip2-1.0.8.tar.gz"
               "ab5a03176ee106d3f0fa90e381da478ddae405918153cca248e682cd0c4a2269"
               (list "https://sourceware.org/pub/bzip2/bzip2-1.0.8.tar.gz")
               (source-directory "bzip2-1.0.8")
               (configure-command ":")
               (prepare-commands "sed -i 's/^CFLAGS=-Wall/CFLAGS=-fPIC -Wall/' Makefile")
               (make-flags "CC=x86_64-unknown-linux-gnu-gcc" "PREFIX=@output:out")
               (test-target "test")))

(define libffi
  (gnu-package "libffi-3.8.3" "libffi-3.8.3.tar.gz"
               "ec4eced49619165c5a18a66b00a0a501250e74eb1b0e7b6547c8beabf95a98e2"
               (list "https://github.com/libffi/libffi/releases/download/v3.8.3/libffi-3.8.3.tar.gz")
               (configure-flags "--disable-static" "--disable-docs")
               (without-tests "the test suite needs DejaGnu, which ruix does not package yet")))

;; The amalgamation, with its autosetup configure script.
(define sqlite
  (gnu-package "sqlite-3.55.0" "sqlite-autoconf-3550000.tar.gz"
               "1d9c4569215c99f8e8e1c4a8aa405a89105de45bb1ce010a6bfba9dfa74049e8"
               (list "https://sqlite.org/2026/sqlite-autoconf-3550000.tar.gz")
               (source-directory "sqlite-autoconf-3550000")
               (configure-command "./configure --prefix=\"${PREFIX}\" --disable-static")
               (without-tests "the amalgamation release has no test suite (SQLite's is Tcl, in its full source tree)")))

;; OpenSSL with its own Configure; certificates are the system's
;; (/etc/ssl). Its test suite runs in the build.
(define openssl-gnu
  (gnu-package "openssl-3.5.10-gnu" "openssl-3.5.10.tar.gz"
               "809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03"
               (list "https://github.com/openssl/openssl/releases/download/openssl-3.5.10/openssl-3.5.10.tar.gz")
               (source-directory "openssl-3.5.10")
               (configure-command
                "./Configure --prefix=\"${PREFIX}\" --libdir=lib --openssldir=/etc/ssl shared linux-x86_64 ${LDFLAGS}")
               (test-target "test")
               ;; c_rehash is a Perl script, which would put Perl (and the
               ;; bootstrap compiler its configuration records) in every
               ;; closure using OpenSSL; `openssl rehash` does the same.
               (post-install-commands "rm \"${PREFIX}/bin/c_rehash\"")
               ;; Generated scripts (util/wrap.pl) start with HASHBANGPERL,
               ;; by default /usr/bin/env perl. Two tests are skipped: test_errstr compares OpenSSL's error
               ;; messages with Perl's, and ruix's Perl is linked against musl,
               ;; whose messages differ from glibc's; test_ocsp_cert_chain
               ;; waits for an s_server OCSP response that does not arrive in
               ;; the build sandbox.
               (build-environment (environment "HARNESS_JOBS" "2")
                                  (environment "TESTS" "-test_errstr -test_ocsp_cert_chain")
                                  (environment "HASHBANGPERL" "@input:perl-5.42.3/bin/perl"))))

(define libraries
  (declarations zlib-gnu xz-gnu bzip2-gnu libffi sqlite openssl-gnu
                (security-identity "zlib-1.4-gnu" "cpe:2.3:a:zlib:zlib:1.4")
                (security-identity "xz-5.8.5-gnu" "cpe:2.3:a:tukaani:xz:5.8.5")
                (security-identity "bzip2-1.0.8-gnu" "cpe:2.3:a:bzip:bzip2:1.0.8")
                (security-identity "libffi-3.8.3" "cpe:2.3:a:libffi_project:libffi:3.8.3")
                (security-identity "sqlite-3.55.0" "cpe:2.3:a:sqlite:sqlite:3.55.0")
                (security-identity "openssl-3.5.10-gnu" "cpe:2.3:a:openssl:openssl:3.5.10")))

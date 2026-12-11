;; GNU time: runs a program and reports the resources it used.
;;   ruix build scheme/packages/time.scm --store DIR
;; The hash is of time-1.10.tar.xz as two GNU mirrors served it
;; (mirrors.kernel.org and ftpmirror.gnu.org agreed, 2026-12-11), and the
;; release's detached signature (time-1.10.tar.xz.sig) verified with
;; gpgv against the GNU keyring (gnu-keyring.gpg): good signature from
;; Collin Funk, RSA key 2371185508D1317BD578E5CC8CE6491AE30D7D75.
(import "../lib/build-system.scm")

(define time
  (gnu-package "time-1.10" "time-1.10.tar.xz"
               "706bf7b8444ca9eb9037e9eda18e1d0eb7c2327ae7d8c2ce3a4823c5f80c7b11"
               (gnu-mirror "time/time-1.10.tar.xz")
               (test-target "check")))

(module time
        (root "time-1.10" "out")
        (root "time-1.10-check" "out"))

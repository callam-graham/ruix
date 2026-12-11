;; GNU Hello, the worked example of the manual's package guides: a
;; configure && make && make install package with its test suite.
;;   ruix build scheme/packages/hello.scm --store DIR
;; The hash is of hello-2.12.2.tar.gz as two GNU mirrors served it
;; (mirrors.kernel.org and ftpmirror.gnu.org agreed, 2026-12-11).
(import "../lib/build-system.scm")

(define hello
  (gnu-package "hello-2.12.2" "hello-2.12.2.tar.gz"
               "5a9a996dc292cc24dcf411cee87e92f6aae5b8d13bd9c6819b4c7a9dce0818ab"
               (gnu-mirror "hello/hello-2.12.2.tar.gz")
               (test-target "check")))

(module hello
        (root "hello-2.12.2" "out")
        (root "hello-2.12.2-check" "out"))

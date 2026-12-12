;; json-c, the worked example of cmake-package (build-system.scm): a C
;; library built with CMake, its tests run by ctest in the build, linked
;; dynamically against glibc.
;;   ruix build scheme/packages/json-c.scm --store DIR
;; json-c publishes no checksum; the hash is of the release archive as
;; json-c's release bucket served it (2026-12-11).
(import "../lib/build-system.scm")

;; One test writes a byte with xxd, which ruix does not have; printf does.
(include-text json-c-no-xxd-patch "patches/json-c-0.19-no-xxd.patch")

(define json-c
  (cmake-package "json-c-0.19" "json-c-0.19.tar.gz"
                 "37ad0249902e301bd9052bf712e511fcc6acff4ecaad4b5900aad9ce564e26de"
                 (list "https://s3.amazonaws.com/json-c_releases/releases/json-c-0.19.tar.gz")
                 (patches json-c-no-xxd-patch)))

(module json-c
        (root "json-c-0.19" "out"))

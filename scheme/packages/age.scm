;; age, the worked example of go-package (go-build-system.scm): a Go
;; program (file encryption, with post-quantum ML-KEM hybrid recipients),
;; built offline against its pinned modules, statically, its tests run in
;; the build.
;;   ruix build scheme/packages/age.scm --store DIR
;; The source is GitHub's archive of the v1.4.0 tag; the modules are in
;; scheme/lib/age-go-modules.scm (`ruix import go-modules go.sum`, each
;; checked against go.sum).
(import "../lib/go-build-system.scm")
(import "../lib/age-go-modules.scm")

(define age
  (go-package "age-1.4.0" "age-1.4.0.tar.gz"
              "9f0d15f26b5cc6c8f5770ba7442c3d42196eb8a10f9ac136c8dae06408a74a72"
              (list "https://github.com/FiloSottile/age/archive/refs/tags/v1.4.0.tar.gz")
              age-go-modules
              (go-packages "./cmd/...")
              (go-ldflags "-X main.Version=v1.4.0")))

(module age
        (root "age-1.4.0" "out"))

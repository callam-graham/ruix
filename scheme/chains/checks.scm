;; Package test suites (Phase 17): each `<package>-check` derivation runs
;; an ordinary build of the package, then its tests. chain.yml builds these
;; after R2.12.
;;   ruix build scheme/chains/checks.scm --store DIR
(import "../lib/system-x86_64.scm")
(module (declarations system-x86_64)
        (root "zlib-1.4-check" "out"))

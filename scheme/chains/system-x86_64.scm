;; Phase 7 R2.12 entry point: the Phase 3-5 system packages (musl, BusyBox,
;; zlib, OpenSSH, Linux API headers) built on the R2 toolchain, from the
;; stage0 seed.
;;   ruix build scheme/chains/system-x86_64.scm --store DIR
(import "../lib/system-x86_64.scm")
(module (declarations system-x86_64)
        (root "musl-1.2.5" "out")
        (root "busybox-1.37.0" "out")
        (root "zlib-1.3.2" "out")
        (root "openssh-9.9p2" "out")
        (root "linux-headers-6.12.73" "out")
        (root "openssl-3.6.0" "out")
        (root "core-profile" "out")
        (root "setgroups-shim" "out"))

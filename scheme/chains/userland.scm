;; The commands of installed systems without BusyBox (Phase 28,
;; scheme/lib/userland.scm).
;;   ruix build scheme/chains/userland.scm --store DIR
(import "../lib/userland.scm")
(module userland
        (root "base-profile" "out")
        (root "uutils-coreutils-0.13.0" "out")
        (root "uutils-findutils-0.11.0" "out")
        (root "uutils-diffutils-0.6.0" "out")
        (root "uutils-grep-0.2.0" "out")
        (root "uutils-sed-0.3.0" "out")
        (root "dash-0.5.13.6" "out")
        (root "brush-0.5.0" "out")
        (root "edit-2.0.0" "out")
        (root "procs-0.14.12" "out")
        (root "ruix-base-0.1.0" "out")
        (root "util-linux-2.42.4" "out")
        (root "iproute2-7.4.0" "out")
        (root "nushell-0.118.0" "out")
        (root "ntpd-rs-1.9.0" "out"))

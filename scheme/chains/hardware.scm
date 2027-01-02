;; Hardware support (Phase 25): the desktop kernel with its modules, the
;; firmware subsets, CPU microcode and GRUB for UEFI.
;;   ruix build scheme/chains/hardware.scm --store DIR
(import "../lib/linux-desktop.scm")
(import "../lib/linux-firmware.scm")
(import "../lib/microcode.scm")
(import "../lib/grub.scm")
(module (declarations linux-desktop linux-firmware cpu-microcode grub)
        (root "linux-6.12.121-desktop" "out")
        (root "linux-firmware-desktop-20261124" "out")
        (root "linux-firmware-net-20261124" "out")
        (root "amd-microcode-20261124" "out")
        (root "intel-microcode-20261110" "out")
        (root "grub-efi-2.14" "out"))

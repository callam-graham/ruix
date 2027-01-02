;; CPU microcode: fixes from AMD and Intel for their CPUs, security fixes
;; among them, which the CPU forgets at power-off. An operating-system
;; names them, and ruix puts them in front of the initramfs, where the
;; kernel loads the running CPU's before anything else
;; (docs/manual/src/hardware.md):
;;
;;   (microcode (list "amd-microcode-20261124" "intel-microcode-20261110"))
;;   (definitions ... cpu-microcode)
;;
;; - amd-microcode: linux-firmware's amd-ucode (linux-firmware.scm);
;; - intel-microcode: Intel's release. 06-4f-01 (Broadwell-E/EP/EX), which
;;   Intel ships apart because loading it into a running system needs
;;   kernel fixes, is included: ruix loads microcode only at boot (its
;;   kernels have CONFIG_MICROCODE_LATE_LOADING off).
(import "build-system.scm")
(import "linux-firmware.scm")

(define cpu-microcode
  (declarations
   (%firmware-subset "amd-microcode" (list "amd-ucode/"))
   (gnu-package "intel-microcode-20261110"
                "intel-microcode-20261110.tar.gz"
                "989a5cd345808babee491da69ed80ae5741697bc87743a71d0ba611f3fd6afa5"
                (list "https://github.com/intel/Intel-Linux-Processor-Microcode-Data-Files/archive/refs/tags/microcode-20261110.tar.gz")
                (source-directory "Intel-Linux-Processor-Microcode-Data-Files-microcode-20261110")
                (configure-command
                 (string-append
                  "mkdir -p \"${PREFIX}/lib/firmware/intel-ucode\" \"${PREFIX}/share/licenses/intel-microcode\"; "
                  "cp intel-ucode/* intel-ucode-with-caveats/* \"${PREFIX}/lib/firmware/intel-ucode/\" || exit 1; "
                  "cp license releasenote.md \"${PREFIX}/share/licenses/intel-microcode/\"; "
                  "printf 'all:\\ninstall:\\n' > Makefile"))
                (without-tests "microcode is data, signed by Intel and checked by the CPU"))))

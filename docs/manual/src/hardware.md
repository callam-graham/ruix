# Hardware and boot

## Checking a machine

`bootstrap/hardware-report.py` tells you whether ruix's kernel supports a
machine. It runs in two steps, so the first can run on any Linux machine
without ruix:

```sh
python3 hardware-report.py collect > machine.json       # on the machine
python3 bootstrap/hardware-report.py compare machine.json \
    --config <kernel>/config --source <unpacked Linux source> [--modules yes]
```

`collect` reads `/sys` and `/proc`: the CPU, PCI and USB devices with
their drivers, network and block devices, loaded modules, and whether the
machine booted with UEFI or BIOS. `compare` maps every driver in use to
the kernel option that builds it and reports whether ruix's kernel has
it. Use `--modules yes` for the desktop kernel, whose drivers may be
modules. A report describes one machine: keep it private.

## Kernels

| Kernel | For | Drivers |
|---|---|---|
| `linux-6.12.121-server` | servers and routers | built in: Intel, Broadcom, Aquantia and USB Ethernet, NVMe, SATA, USB storage, SD/MMC, sensors, watchdogs; nftables, WireGuard, VLANs, bridges. No modules |
| `linux-6.12.121-desktop` | desktops and laptops | the server kernel's, plus graphics (AMD, Intel), Wi-Fi, Bluetooth, sound, webcams and game controllers as loadable modules (`scheme/lib/linux-desktop.scm`) |

Drivers for storage and the network are built into both, so the
initramfs needs no modules.

### Modules and firmware

On a desktop, load the modules and give the kernel its firmware:

```scheme
(service kernel-modules-service-type
         (kernel-modules-configuration "linux-6.12.121-desktop"
           (kernel-firmware "linux-firmware-desktop-20261124")
           (load-modules "uvcvideo")))
```

(`scheme/lib/services/hardware.scm`; add `linux-desktop` and
`linux-firmware` to the definitions.) The kernel argument must name the
operating-system's kernel.

- `/lib/modules` points at the kernel's modules, read-only in the store:
  `/lib` is the system profile's `lib`, whose `modules` link names
  `/run/ruix/modules`, which activation points at the kernel's
  (`base-profile` and `desktop-profile` have the link; a system profile
  built with `system-profile` from other links gets it from `(list "lib/modules" "" "/run/ruix/modules")`).
  Activation never writes through a link into the store.
- `/sbin/modprobe` is ruix's own (`crates/devices`): the kernel runs it to load modules it
  needs itself (a sound card's codec drivers, say).
- The service `kernel-modules` loads the module of every device present
  at boot, then those in `load-modules`. It keeps running to load the
  modules of devices plugged in later. It runs as root with only
  `CAP_SYS_MODULE`.
- The kernel loads firmware from the firmware package.

Without udev, device files belong to root. `(device-group "snd" "audio")`
gives the files under `/dev/snd` (sound cards) to the group audio (mode
0660), those present after the boot's modules load and those added
later; the group must be declared in the operating system's `groups`.

Firmware comes from linux-firmware (`scheme/lib/linux-firmware.scm`), in
subsets:

| Package | Holds |
|---|---|
| `linux-firmware-desktop-20261124` | graphics (AMD, Intel), Wi-Fi and Bluetooth (Intel, MediaTek, Realtek), Realtek Ethernet |
| `linux-firmware-net-20261124` | server Ethernet adapters (Realtek, Intel E800 series, Broadcom NetXtreme II) |

A server whose built-in network driver needs firmware uses
`(service kernel-firmware-service-type "linux-firmware-net-20261124")`.

### Locking modules on servers

A server's drivers are all built in. `(service
kernel-module-lock-service-type)` makes the kernel refuse every module
after activation (`kernel.modules_disabled`), which only a reboot undoes.
A compromised service can then not load kernel code.

## CPU microcode

AMD and Intel fix faults in their CPUs, security faults among them, with
microcode, which a CPU forgets when it loses power. A machine's firmware
loads the version it was shipped with; the kernel can load a newer one at
every boot. Name the packages (`scheme/lib/microcode.scm`):

```scheme
(microcode (list "amd-microcode-20261124" "intel-microcode-20261110"))
```

and add `cpu-microcode` to the definitions. Naming both makes a system
that suits any machine, as the kernel picks the running CPU's; a machine
that will keep its CPU needs only its maker's.

| Package | Holds | Size |
|---|---|---|
| `amd-microcode-20261124` | AMD, from linux-firmware | 0.3 MiB |
| `intel-microcode-20261110` | Intel's release for its CPUs | 19 MiB |

ruix writes them to the boot partition as `microcode-<hash>.cpio`, which
the boot loader puts in front of the initramfs. Generations with the same
microcode share the file, and each generation boots with its own, so
`ruix system roll-back` and a reboot also bring back the previous
microcode. `ruix system switch` adds a new version's file, which takes
effect at the next reboot, and `ruix system delete-generations` removes
files no generation uses.

After a reboot, look at the version in use:

```sh
grep -m1 microcode /proc/cpuinfo
dmesg | grep microcode
```

`Updated early from:` in the kernel's messages means that the kernel
loaded a newer version than the firmware's. Without that line, the
firmware's is already as new, or there is none for this CPU. Virtual
machines use their host's microcode, so name these packages on the host.

A machine installed before 2026-12-25 has two limits:

- Its boot partition is 64 MiB (now 256 MiB), which holds Intel's
  microcode and a few kernels. If `ruix system switch` reports that the
  partition is full, delete old generations.
- Its `/sbin/ruix` does not know about microcode and ignores it when
  switching. Install a new `ruix` first.

## UEFI and BIOS

Every ruix image boots on BIOS machines through Syslinux. Naming GRUB in
the bootloader makes the same image boot on UEFI machines too:

```scheme
(bootloader (syslinux-bootloader "image-tools-profile" "grub-efi-2.14"))
```

(add `grub`, from `scheme/lib/grub.scm`, to the definitions). The boot
partition then is an EFI system partition holding GRUB at the path
firmware looks for (`EFI/BOOT/BOOTX64.EFI`), next to Syslinux. GRUB's
menu, `grub/grub.cfg`, is written from `syslinux.cfg` whenever ruix
changes it: `ruix image select`, `ruix system switch`, `roll-back` and
`delete-generations` keep both loaders on the same default and entries.
No firmware boot entry needs adding, so `ruix system install` works the
same on either kind of machine.

Kernels print to the screen and to the first serial port.

Secure Boot is not supported yet: turn it off in the firmware's setup.

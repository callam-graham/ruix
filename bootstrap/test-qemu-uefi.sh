#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 25 gate, UEFI boot: an image of two generations, A then B (A the
# default), whose bootloader names GRUB for UEFI (scheme/lib/grub.scm),
# booted by QEMU with UEFI firmware (OVMF).
# - `ruix image select` on this host makes B the default (in syslinux.cfg
#   and GRUB's grub.cfg alike); the machine boots B through GRUB
#   (/sys/firmware/efi exists).
# - `ruix system roll-back` on the machine makes A the default again;
#   after a reboot A runs.
# The same image boots with SeaBIOS (Syslinux), as every ruix image does.
# A has AMD's and Intel's CPU microcode, B only AMD's: each boot entry
# names its own archive, in front of the initramfs, and both loaders boot
# with it; deleting B on the machine removes B's archive and keeps A's.
# (A virtual CPU does not take microcode: whether an update is applied can
# only be seen on a real machine.)
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools
#                      and grub-efi-2.14, amd-microcode and intel-microcode
#                      (scheme/chains/hardware.scm; built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 here
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_OVMF_CODE, RUIX_OVMF_VARS (default
# /usr/share/OVMF/OVMF_{CODE,VARS}_4M.fd), RUIX_QEMU_INIT, RUIX_QEMU_RUIX
# (else built here; the static builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image=$RUIX_QEMU_IMAGE
ovmf_code=${RUIX_OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}
ovmf_vars=${RUIX_OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}
for f in "$ovmf_code" "$ovmf_vars"; do [[ -f $f ]] || { echo "no UEFI firmware at $f" >&2; exit 2; }; done
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
pid=
cleanup() {
  [[ -n $pid ]] && { kill -TERM "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; } || true
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  [[ -d "$work/store/store" ]] && find "$work/store/store" -type d -exec chmod u+rwx {} +
  rm -rf "$work"
}
trap cleanup EXIT

cargo build -q -p ruix-cli
init=${RUIX_QEMU_INIT:-}
if [[ -z $init ]]; then
  RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release \
    --target x86_64-unknown-linux-musl -p ruix-supervisor --bin steelman
  init=target/x86_64-unknown-linux-musl/release/steelman
fi
machine_ruix=${RUIX_QEMU_RUIX:-}
if [[ -z $machine_ruix ]]; then
  RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release \
    --target x86_64-unknown-linux-musl -p ruix-cli
  machine_ruix=target/x86_64-unknown-linux-musl/release/ruix
fi
ruix=$PWD/target/debug/ruix
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"

pick() { ls -d "$source_store"/store/*-"$1"-out | head -n1; }
openssh=$(pick openssh-10.6p2)
musl=$(pick musl-1.2.6)
mkdir -p "$work/bin"
for program in "$openssh/bin/ssh" "$openssh/bin/ssh-keygen"; do
  cat > "$work/bin/$(basename "$program")" <<EOF
#!/bin/sh
exec "$RUIX_BWRAP" --ro-bind "$source_store/store" /ruix/store \\
  --ro-bind "$musl/lib/libc.so" /lib/ld-musl-x86_64.so.1 \\
  --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \\
  --bind "$work" "$work" --dev /dev --proc /proc --chdir "$work" --die-with-parent \\
  "/ruix/store/${program#"$source_store"/store/}" "\$@"
EOF
  chmod +x "$work/bin/$(basename "$program")"
done
export PATH="$work/bin:$PATH"
ssh-keygen -q -t mldsa44-ed25519 -N '' -f "$work/clientkey"

system() {  # host name, microcode packages
  cat > "$work/os-$1.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-x86_64.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/grub.scm")
(import "channel:ruix/scheme/lib/microcode.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(operating-system
  (host-name "$1")
  (kernel "linux-6.12.121")
  (microcode (list $2))
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile" "grub-efi-2.14"))
  (packages (list "core-profile"))
  (definitions linux-x86_64 image-tools grub userland cpu-microcode)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service openssh-service-type
                  (openssh-configuration "core-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")"))))))
EOF
}
system uefi-a '"amd-microcode-20261124" "intel-microcode-20261110"'
system uefi-b '"amd-microcode-20261124"'
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen_a=$("$ruix" system build "$work/os-uefi-a.scm" --store "$store" | tail -n1)
gen_b=$("$ruix" system build "$work/os-uefi-b.scm" --store "$store" | tail -n1)
echo "generations: A $gen_a, B $gen_b"
"$ruix" image "$gen_a" "$gen_b" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 1024
cp "$ovmf_vars" "$work/vars.fd"

# The boot partition: each entry's microcode archive, before the initramfs.
mcopy -n -i "$image@@1M" ::/syslinux.cfg ::/grub/grub.cfg "$work/"
microcode_of() {  # generation: its archive, the same in both loaders
  local file
  file=$(sed -n "/^LABEL $1\$/,/APPEND/s|^  INITRD /\(microcode-[0-9a-f]*\.cpio\),/initramfs\.cpio\.gz\$|\1|p" "$work/syslinux.cfg")
  [[ -n $file ]] && grep -A3 "gen-$1 {" "$work/grub.cfg" | grep -qx "    initrd /$file /initramfs.cpio.gz" && echo "$file"
}
ucode_a=$(microcode_of "$gen_a") && ucode_b=$(microcode_of "$gen_b") && [[ $ucode_a != "$ucode_b" ]] ||
  { echo "boot entries lack their microcode" >&2; cat "$work/syslinux.cfg" "$work/grub.cfg" >&2; exit 1; }
mcopy -n -i "$image@@1M" "::/$ucode_a" "::/$ucode_b" "$work/"
amd=$(pick amd-microcode-20261124)/lib/firmware/amd-ucode; intel=$(pick intel-microcode-20261110)/lib/firmware/intel-ucode
for file in "$ucode_a" "$ucode_b"; do
  mkdir "$work/$file.d"; (cd "$work/$file.d" && cpio -id --quiet < "$work/$file")
  cat "$amd"/*.bin | cmp - "$work/$file.d/kernel/x86/microcode/AuthenticAMD.bin"
done
cat "$intel"/* | cmp - "$work/$ucode_a.d/kernel/x86/microcode/GenuineIntel.bin"
[[ ! -e "$work/$ucode_b.d/kernel/x86/microcode/GenuineIntel.bin" ]]
echo "microcode: A boots with $ucode_a (AMD, Intel), B with $ucode_b (AMD), as packaged, before the initramfs in Syslinux's and GRUB's entries"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
boot=0
start() {  # boot with UEFI firmware; wait for SSH
  boot=$((boot + 1))
  qemu-system-x86_64 "${accel[@]}" -m 768 -machine q35 \
    -drive "if=pflash,format=raw,readonly=on,file=$ovmf_code" \
    -drive "if=pflash,format=raw,file=$work/vars.fd" \
    -netdev "user,id=net0,hostfwd=tcp::2222-:22" -device e1000,netdev=net0 \
    -drive "file=$image,format=raw,if=none,id=disk" -device ide-hd,drive=disk,bootindex=0 \
    -display none -serial "file:$work/serial-$boot.log" -monitor none -no-reboot &
  pid=$!
  for _ in $(seq 1 900); do vm true 2>/dev/null && return; kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  echo "boot $boot: no SSH" >&2; tail -n 40 "$work/serial-$boot.log" >&2; exit 1
}
stop() {  # power off and wait for QEMU to exit
  vm "/sbin/ruix ctl poweroff" >/dev/null 2>&1 || true
  for _ in $(seq 1 120); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
  pid=
}
running() {  # the host name and generation running
  echo "$(vm "/bin/busybox hostname") $(vm "/bin/busybox cat /proc/cmdline" | grep -o 'ruix_generation=[^ ]*' | cut -d= -f2)"
}

"$ruix" image select "$image" "$gen_b" --tools "$(pick image-tools-profile)" --store "$store"
start
[[ $(running) == "uefi-b $gen_b" ]] || { echo "boot 1 runs $(running), not B" >&2; exit 1; }
vm "[ -d /sys/firmware/efi ]" || { echo "the machine did not boot through UEFI" >&2; exit 1; }
echo "UEFI: B selected from this host (ruix image select); OVMF boots the image through GRUB into B ($(vm "/bin/busybox cat /sys/firmware/efi/fw_platform_size")-bit UEFI)"

vm "/sbin/ruix system roll-back" | tee "$work/rollback.txt"
stop
start
[[ $(running) == "uefi-a $gen_a" ]] || { echo "after roll-back: $(running), not A" >&2; exit 1; }
echo "roll-back: ruix system roll-back on the machine made A GRUB's default; after a reboot A runs"
vm "/sbin/ruix system delete-generations $gen_b" | tee "$work/delete.txt"
grep -q "removed 1 microcode file(s)" "$work/delete.txt"
stop
boot_files=$(mdir -b -i "$image@@1M" ::/)
grep -q "$ucode_a" <<<"$boot_files" && ! grep -q "$ucode_b" <<<"$boot_files" ||
  { echo "wrong microcode files after deleting B: $boot_files" >&2; exit 1; }
echo "microcode: deleting B on the machine removed its archive and kept A's"

# The same image on BIOS firmware (SeaBIOS and Syslinux).
qemu-system-x86_64 "${accel[@]}" -m 768 \
  -netdev "user,id=net0,hostfwd=tcp::2222-:22" -device e1000,netdev=net0 \
  -drive "file=$image,format=raw,if=ide,index=0" -boot c \
  -display none -serial "file:$work/serial-bios.log" -monitor none -no-reboot &
pid=$!
for _ in $(seq 1 900); do vm true 2>/dev/null && break; sleep 1; done
[[ $(running) == "uefi-a $gen_a" ]] || { echo "BIOS boot: $(running)" >&2; exit 1; }
vm "[ ! -d /sys/firmware/efi ]" || { echo "the BIOS boot reports UEFI" >&2; exit 1; }
echo "BIOS: the same image boots A, the same default, with SeaBIOS and Syslinux"
stop
echo "Phase 25 UEFI gate passed"

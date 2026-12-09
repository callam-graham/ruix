#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 11 installer: an installer image is an ordinary ruix image whose
# store also holds the target generation, the kernel, BusyBox and the image
# tools; on the running installer, `ruix image <target> --output /dev/sdX`
# writes the target system onto a disk with tools from the store. This boots
# the installer with a second, blank disk, installs onto it over SSH, then
# boots the installed disk alone and checks the target generation runs with
# its own store.
#
# Inputs as for bootstrap/test-qemu-live.sh, and RUIX_IMAGE_TOOLS (required:
# the installer installs with the store's image tools).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
for var in RUIX_SOURCE_STORE RUIX_PROFILE RUIX_KERNEL RUIX_BUSYBOX RUIX_SETGROUPS_SHIM RUIX_QEMU_IMAGE RUIX_IMAGE_TOOLS; do
  need "$var"
done
source_store=$(realpath "$RUIX_SOURCE_STORE")
profile=${RUIX_PROFILE#/ruix/store/}
kernel=$(realpath "$RUIX_KERNEL")
busybox=$(realpath "$RUIX_BUSYBOX")
logical() { local p; p=$(realpath "$1"); echo "/ruix/store/${p#"$source_store/store/"}"; }
object() { local p=${1#/ruix/store/}; echo "${p%%/*}"; }
kernel_path=$(logical "$RUIX_KERNEL")
busybox_path=$(logical "$RUIX_BUSYBOX")
if [[ $RUIX_SETGROUPS_SHIM == /ruix/store/* ]]; then shim_path=$RUIX_SETGROUPS_SHIM; else shim_path=$(logical "$RUIX_SETGROUPS_SHIM"); fi
tools=${RUIX_IMAGE_TOOLS#/ruix/store/}
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
qemu_pid=
stop_vm() { [[ -z $qemu_pid ]] || { kill -TERM "$qemu_pid" 2>/dev/null; wait "$qemu_pid" 2>/dev/null; qemu_pid=; } || true; }
cleanup() {
  stop_vm
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  [[ -d "$work/store/store" ]] && find "$work/store/store" -type d -exec chmod u+rwx {} +
  rm -rf "$work"
}
trap cleanup EXIT

cargo build -q -p ruix-cli
init=${RUIX_QEMU_INIT:-}
if [[ -z $init ]]; then
  RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release \
    --target x86_64-unknown-linux-musl -p ruix-supervisor --bin ruix-init
  init=target/x86_64-unknown-linux-musl/release/ruix-init
fi
machine_ruix=${RUIX_QEMU_RUIX:-}
if [[ -z $machine_ruix ]]; then
  RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release \
    --target x86_64-unknown-linux-musl -p ruix-cli
  machine_ruix=target/x86_64-unknown-linux-musl/release/ruix
fi
ruix=target/debug/ruix
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
ssh-keygen -q -t ed25519 -N '' -f "$work/clientkey"

make_generation() {  # name extra-packages...
  local name=$1; shift
  python3 - "$work/manifest-$name.json" "$work/roots-$name.json" "$profile" "$work/clientkey.pub" "$name" \
    "$kernel_path" "$busybox_path" "/ruix/store/$tools" "$shim_path" "$@" <<'PY'
import json, sys
out, roots, profile, pub_file, name, kernel, busybox, tools, shim, *extra = sys.argv[1:]
pub = open(pub_file).read()
p = "/ruix/store/" + profile
bb = p + "/bin/busybox"
sshd = (f"D=/etc/ruix/ssh; {bb} mkdir -p $D /run /var/empty; "
        f"{bb} chown 0:0 /var/empty; {bb} chmod 755 /var/empty; "
        f"[ -e $D/ssh_host_ed25519_key ] || {p}/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key; "
        f"LD_PRELOAD=/ruix/local/lib/setgroups-shim.so exec {p}/sbin/sshd -D -e -f $D/sshd_config")
manifest = {
    "ir_version": 1, "name": name, "packages": [profile] + extra,
    "accounts": {"root": {"uid": 0, "gid": 0, "home": "/root", "shell": "/bin/sh"},
                 "sshd": {"uid": 74, "gid": 74, "home": "/var/empty", "shell": "/bin/sh"}},
    "static_files": {
        "/etc/ruix/revision": name + "\n",
        "/etc/ruix/ssh/authorized_keys": pub,
        "/etc/ruix/ssh/sshd_config": "Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nUsePAM no\nSshdSessionPath /libexec/sshd-session\nSshdAuthPath /libexec/sshd-auth\n",
    },
    "activation": [],
    "services": {"sshd": {"command": [p + "/bin/sh", "-c", sshd], "environment": {}, "requires": [],
                          "user": "root", "group": "root", "restart_limit": 3}},
    "provenance": {"demo": "Phase 11 installer gate", "profile": profile},
}
if name == "installed":
    # Boot files the installer takes from the target's provenance.
    manifest["provenance"].update({"kernel": kernel, "initrd-busybox": busybox,
                                   "image-tools": tools, "ssh-shim": shim})
    for path in (kernel, busybox, tools, shim):
        obj = path[len("/ruix/store/"):].split("/")[0]
        if obj not in manifest["packages"]:
            manifest["packages"].append(obj)
            extra.append(obj)
json.dump(manifest, open(out, "w"))
json.dump({k: "/ruix/store/" + k for k in [profile] + extra}, open(roots, "w"))
PY
  "$ruix" system import "$work/manifest-$name.json" --roots "$work/roots-$name.json" --store "$store" | tail -n1
}
target=$(make_generation installed)
# The installer carries what installing needs: the kernel, BusyBox, the
# image tools and the SSH shim (and the target generation, added below).
installer=$(make_generation installer "$(object "$kernel_path")" "$(object "$busybox_path")" "$tools" "$(object "$shim_path")")
echo "generations: installer $installer, target $target"
"$ruix" image "$installer" "$target" --store "$store" --kernel "$kernel" --busybox "$busybox" \
  --init "$init" --ruix "$machine_ruix" --ssh-shim "$shim_path" --output "$image" \
  --size-mib 2048 --tools "$RUIX_IMAGE_TOOLS"
disk="$work/target.img"
truncate -s 1200M "$disk"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
boot() {  # label drives...
  local label=$1; shift
  qemu-system-x86_64 "${accel[@]}" -m 1024 -netdev user,id=net0,hostfwd=tcp::2222-:22 \
    -device e1000,netdev=net0 "$@" -boot c \
    -display none -serial "file:$work/serial-$label.log" -monitor none -no-reboot &
  qemu_pid=$!
  for _ in $(seq 1 600); do vm true 2>/dev/null && { echo "boot $label: SSH up"; return; }; sleep 1; done
  echo "boot $label: no SSH" >&2; tail -n 30 "$work/serial-$label.log" >&2; exit 1
}
boot installer -drive "file=$image,format=raw,if=ide,index=0" -drive "file=$disk,format=raw,if=ide,index=1"
[[ $(vm /bin/busybox cat /etc/ruix/revision) == installer ]]
# Refused without confirmation; then installed with --yes.
if vm "echo /dev/sdz | /sbin/ruix system install $target /dev/sdb" > /dev/null 2>&1; then
  echo "install ran without confirmation" >&2; exit 1
fi
vm "/sbin/ruix system install $target /dev/sdb --yes --size-mib 1024 && echo INSTALLED" | tee "$work/install.out"
grep -qx INSTALLED "$work/install.out"
vm '/bin/busybox kill -TERM 1' || true
wait "$qemu_pid" 2>/dev/null || true
qemu_pid=
echo "installer: wrote generation $target to /dev/sdb"

boot installed -drive "file=$disk,format=raw,if=ide,index=0"
state=$(vm '/bin/busybox cat /etc/ruix/revision; /bin/busybox readlink /ruix/current; /sbin/ruix gc --dry-run --store /ruix | /bin/busybox wc -l')
[[ $(sed -n 1p <<<"$state") == installed && $(sed -n 2p <<<"$state") == "generations/$target" ]] \
  || { echo "installed system: $state" >&2; exit 1; }
echo "installed disk boots generation $target alone; its store has $(sed -n 3p <<<"$state") collectable object(s)"
stop_vm
echo "Phase 11 installer check passed"

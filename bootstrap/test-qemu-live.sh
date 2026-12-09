#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 11 gate, live operations: boot generation "first" in QEMU, then from
# the host `ruix deploy` generation "second" over SSH (a changed service
# configuration, applied without a reboot), then a generation whose changed
# service fails to start (refused; "second" keeps running), then reboot and
# check the boot loader now defaults to "second".
#
# Inputs as for bootstrap/test-qemu-boot.sh: RUIX_SOURCE_STORE, RUIX_PROFILE,
# RUIX_KERNEL, RUIX_BUSYBOX, RUIX_SETGROUPS_SHIM, RUIX_QEMU_IMAGE, and
# optionally RUIX_IMAGE_TOOLS. ruix-init and a static ruix for the machine
# are built from this checkout (the static ruix needs x86_64-linux-musl-gcc
# on PATH) unless RUIX_QEMU_INIT / RUIX_QEMU_RUIX name them.
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
for var in RUIX_SOURCE_STORE RUIX_PROFILE RUIX_KERNEL RUIX_BUSYBOX RUIX_SETGROUPS_SHIM RUIX_QEMU_IMAGE; do
  need "$var"
done
source_store=$(realpath "$RUIX_SOURCE_STORE")
profile=${RUIX_PROFILE#/ruix/store/}
kernel=$(realpath "$RUIX_KERNEL")
busybox=$(realpath "$RUIX_BUSYBOX")
if [[ $RUIX_SETGROUPS_SHIM == /ruix/store/* ]]; then
  shim_path=$RUIX_SETGROUPS_SHIM
else
  shim=$(realpath "$RUIX_SETGROUPS_SHIM")
  shim_path=/ruix/store/${shim#"$source_store/store/"}
fi
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
for tool in qemu-system-x86_64 python3 ssh ssh-keygen; do
  command -v "$tool" >/dev/null || { echo "missing host tool: $tool" >&2; exit 77; }
done
work=$(mktemp -d)
qemu_pid=
stop_vm() {
  if [[ -n ${qemu_pid:-} ]]; then
    kill -TERM "$qemu_pid" 2>/dev/null || true
    wait "$qemu_pid" 2>/dev/null || true
    qemu_pid=
  fi
}
cleanup() {
  stop_vm
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  # Store files are hard links into RUIX_SOURCE_STORE: make only the
  # copied directories writable, never the shared files.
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
deploy_pub=$("$ruix" substitute-key generate gate-deploy-1 --secret-out "$work/deploykey")

# Generations differ only in the "web" service and /etc/ruix/revision, so
# a switch keeps sshd and shell running and replaces web.
make_generation() {  # name web-script [extra package] [kernel path]
  python3 - "$work/manifest-$1.json" "$work/roots-$1.json" "$profile" "$work/clientkey.pub" "$1" "$2" "$deploy_pub" "${3:-}" "${4:-}" <<'PY'
import json, sys
out, roots, profile, pub_file, name, web, deploy_pub, extra, kernel = sys.argv[1:]
pub = open(pub_file).read()
p = "/ruix/store/" + profile
bb = p + "/bin/busybox"
sshd = (f"D=/etc/ruix/ssh; {bb} mkdir -p $D /run /var/empty; "
        f"{bb} chown 0:0 /var/empty; {bb} chmod 755 /var/empty; "
        f"[ -e $D/ssh_host_ed25519_key ] || {p}/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key; "
        f"LD_PRELOAD=/ruix/local/lib/setgroups-shim.so exec {p}/sbin/sshd -D -e -f $D/sshd_config")
manifest = {
    "ir_version": 1, "name": "live-" + name, "packages": [profile],
    "accounts": {"root": {"uid": 0, "gid": 0, "home": "/root", "shell": "/bin/sh"},
                 "sshd": {"uid": 74, "gid": 74, "home": "/var/empty", "shell": "/bin/sh"}},
    "static_files": {
        "/etc/ruix/revision": name + "\n",
        "/etc/ruix/authorized-keys": deploy_pub + "\n",
        "/etc/ruix/ssh/authorized_keys": pub,
        "/etc/ruix/ssh/sshd_config": "Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nUsePAM no\nSshdSessionPath /libexec/sshd-session\nSshdAuthPath /libexec/sshd-auth\n",
    },
    "activation": [],
    "services": {
        "shell": {"command": [p + "/bin/sh", "-c", f"{bb} mkdir -p /run/ruix /var/data; exec {bb} sleep 100000"],
                  "environment": {}, "requires": [], "user": "root", "group": "root", "restart_limit": 0},
        "sshd": {"command": [p + "/bin/sh", "-c", sshd],
                 "environment": {}, "requires": [], "user": "root", "group": "root", "restart_limit": 3},
        "web": {"command": [p + "/bin/sh", "-c", web.replace("BB", bb)],
                "environment": {}, "requires": [], "user": "root", "group": "root", "restart_limit": 0},
    },
    "provenance": {"demo": "Phase 11 live operations gate"},
}
package_roots = {profile: p}
if extra:
    # A package the image does not hold, so deploy must send it.
    manifest["packages"].append(extra)
    manifest["provenance"]["profile"] = profile
    package_roots[extra] = "/ruix/store/" + extra
if kernel:
    # The generation's own kernel: switch installs it on the boot partition.
    obj = kernel[len("/ruix/store/"):].split("/")[0]
    manifest["packages"].append(obj)
    manifest["provenance"]["profile"] = profile
    manifest["provenance"]["kernel"] = kernel
    package_roots[obj] = "/ruix/store/" + obj
json.dump(manifest, open(out, "w"))
json.dump(package_roots, open(roots, "w"))
PY
  "$ruix" system import "$work/manifest-$1.json" --roots "$work/roots-$1.json" --store "$store" | tail -n1
}
web_loop() { echo "while true; do echo $1 > /run/web-version; BB sleep 1; done"; }
gen1=$(make_generation first "$(web_loop v1)")
extra=$(cd "$store/store" && ls -d *-zlib-1.4-out | head -n1)
[[ -n $extra ]] || { echo "no zlib-1.4 output in RUIX_SOURCE_STORE" >&2; exit 2; }
kernel_path=/ruix/store/${kernel#"$source_store/store/"}
gen2=$(make_generation second "$(web_loop v2)" "$extra" "$kernel_path")
gen3=$(make_generation broken "echo starting; exit 1" "$extra")
echo "generations: first $gen1, second $gen2, broken $gen3"

tools_args=()
[[ -z ${RUIX_IMAGE_TOOLS:-} ]] || tools_args=(--tools "$RUIX_IMAGE_TOOLS")
"$ruix" image "$gen1" --store "$store" --kernel "$kernel" --busybox "$busybox" \
  --init "$init" --ruix "$machine_ruix" --ssh-shim "$shim_path" --output "$image" \
  --size-mib 1024 "${tools_args[@]}"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
boot() {
  qemu-system-x86_64 "${accel[@]}" -m 1024 -netdev user,id=net0,hostfwd=tcp::2222-:22 \
    -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
    -display none -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
  qemu_pid=$!
  for _ in $(seq 1 600); do
    vm true 2>/dev/null && { echo "boot $1: SSH up"; return; }
    sleep 1
  done
  echo "boot $1: no SSH" >&2; tail -n 30 "$work/serial-$1.log" >&2; exit 1
}
state() {  # revision, current generation, web version, boot id, sshd and web PIDs
  vm '/bin/busybox cat /etc/ruix/revision; /bin/busybox readlink /ruix/current;
      /bin/busybox sleep 2; /bin/busybox cat /run/web-version;
      /bin/busybox cat /proc/sys/kernel/random/boot_id;
      /sbin/ruix ctl --socket /run/ruix/ctl.sock status' 2>/dev/null
}
field() { sed -n "$1p" <<<"$2"; }

boot first
s1=$(state)
[[ $(field 1 "$s1") == first && $(field 3 "$s1") == v1 ]] || { echo "unexpected first state: $s1" >&2; exit 1; }
boot_id=$(field 4 "$s1")
echo "first: revision first, web v1, boot $boot_id"

# 1. A live service configuration change, deployed over SSH.
deploy() {
  "$ruix" deploy "$1" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --secret-key "$work/deploykey" --store "$store" \
    --remote-ruix /sbin/ruix
}
deploy "$gen2" | tee "$work/deploy-second.txt"
grep -q "switched from $gen1 to $gen2" "$work/deploy-second.txt"
grep -q "kept=shell,sshd stopped=web started=web" "$work/deploy-second.txt"
vm "/bin/busybox test -f /ruix/store/$extra/lib/libz.a" || { echo "zlib was not deployed" >&2; exit 1; }
echo "second: deploy sent $extra, which the image did not hold"
s2=$(state)
[[ $(field 1 "$s2") == second ]] || { echo "revision not switched: $s2" >&2; exit 1; }
[[ $(field 2 "$s2") == "generations/$gen2" ]] || { echo "/ruix/current not switched: $s2" >&2; exit 1; }
[[ $(field 3 "$s2") == v2 ]] || { echo "web not reconfigured: $s2" >&2; exit 1; }
[[ $(field 4 "$s2") == "$boot_id" ]] || { echo "the machine rebooted" >&2; exit 1; }
echo "second: deployed live; revision second, web v2, same boot $boot_id, sshd and shell kept"

# 2. A failed activation leaves the running generation in place.
if deploy "$gen3" > "$work/deploy-broken.txt" 2>&1; then
  echo "the broken generation was accepted" >&2; cat "$work/deploy-broken.txt" >&2; exit 1
fi
grep "activation of $gen3 failed" "$work/deploy-broken.txt"
s3=$(state)
[[ $(field 1 "$s3") == second && $(field 2 "$s3") == "generations/$gen2" && $(field 3 "$s3") == v2 ]] \
  || { echo "state after the failed activation: $s3" >&2; exit 1; }
grep -q '^web Running' <<<"$s3" || { echo "web is not running: $s3" >&2; exit 1; }
echo "broken: refused; second still running with web v2"

# 3. The boot loader defaults to the deployed generation.
vm '/bin/busybox sync; /bin/busybox kill -TERM 1' || true
wait "$qemu_pid" 2>/dev/null || true
qemu_pid=
boot again
s4=$(state)
[[ $(field 1 "$s4") == second && $(field 3 "$s4") == v2 && $(field 4 "$s4") != "$boot_id" ]] \
  || { echo "after reboot: $s4" >&2; exit 1; }
echo "reboot: boots second (new boot $(field 4 "$s4"))"
cmdline=$(vm '/bin/busybox cat /proc/cmdline')
grep -q "BOOT_IMAGE=/vmlinuz-${gen2:0:12}" <<<"$cmdline" || { echo "not booted with second's kernel: $cmdline" >&2; exit 1; }
echo "reboot: booted second's own kernel file vmlinuz-${gen2:0:12}, installed by the switch"
stop_vm
echo "Phase 11 live-operations gate passed"

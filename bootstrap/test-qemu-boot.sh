#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 5 gate: two generations in one image, host SSH, rollback with
# `ruix image select`, and mutable-data survival. Inputs come from a store
# holding the source-built chain (scheme/chains/r2-system.scm, r5.scm, r6.scm,
# built or substituted from the substitutes-* releases):
#   RUIX_SOURCE_STORE    store directory holding the profile, kernel and BusyBox
#   RUIX_PROFILE         profile output (store basename or /ruix/store/... path),
#                        e.g. core-profile or full-core-profile
#   RUIX_KERNEL          kernel image file (linux-6.12.121 output)
#   RUIX_BUSYBOX         BusyBox binary for the initramfs (busybox-1.38.0 output)
#   RUIX_SETGROUPS_SHIM  demo-only setgroups shim: setgroups-shim.so in the
#                        setgroups-shim output, as a /ruix/store/... path or
#                        its file in RUIX_SOURCE_STORE
#   RUIX_QEMU_IMAGE      output image path; must not exist
# Optional:
#   RUIX_QEMU_INIT       the steelman to boot (default: built here by cargo)
#   RUIX_IMAGE_TOOLS     image-tools-profile store output (Phase 7 R6): image
#                        assembly, generation selection and the debugfs checks
#                        use its tools instead of the host's
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
for var in RUIX_SOURCE_STORE RUIX_PROFILE RUIX_KERNEL RUIX_BUSYBOX RUIX_SETGROUPS_SHIM RUIX_QEMU_IMAGE; do
  need "$var"
done
source_store=$(realpath "$RUIX_SOURCE_STORE")
profile_id=${RUIX_PROFILE#/ruix/store/}
kernel=$(realpath "$RUIX_KERNEL")
busybox=$(realpath "$RUIX_BUSYBOX")
# The shim is used from its verified store output, not imported as a seed.
if [[ $RUIX_SETGROUPS_SHIM == /ruix/store/* ]]; then
  shim_path=$RUIX_SETGROUPS_SHIM
else
  shim=$(realpath "$RUIX_SETGROUPS_SHIM")
  [[ $shim == "$source_store/store/"* ]] || { echo "RUIX_SETGROUPS_SHIM is not in RUIX_SOURCE_STORE: $shim" >&2; exit 2; }
  shim_path=/ruix/store/${shim#"$source_store/store/"}
fi
image=$RUIX_QEMU_IMAGE
[[ -d "$source_store/store/$profile_id" ]] || { echo "profile not in store: $profile_id" >&2; exit 2; }
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
host_tools=(qemu-system-x86_64 python3 ssh ssh-keygen)
[[ -n ${RUIX_IMAGE_TOOLS:-} ]] || host_tools+=(debugfs mcopy mformat syslinux)
for tool in "${host_tools[@]}"; do
  command -v "$tool" >/dev/null || { echo "missing host tool: $tool" >&2; exit 77; }
done
work=$(mktemp -d)
active_qemu_pid=
cleanup() {
  if [[ -n ${active_qemu_pid:-} ]]; then
    child=$(pgrep -P "$active_qemu_pid" || true)
    [[ -z $child ]] || kill -TERM "$child" 2>/dev/null || true
    kill -TERM "$active_qemu_pid" 2>/dev/null || true
    wait "$active_qemu_pid" 2>/dev/null || true
  fi
  if [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]]; then
    echo "Preserved QEMU staging directory: $work"
    return
  fi
  # Store files are hard-linked to the read-only bootstrap store; only the
  # copied directory inodes are made writable before removing this staging copy.
  if [[ -d "$work/store/store" ]]; then
    find "$work/store/store" -type d -exec chmod u+rwx {} +
  fi
  rm -rf "$work"
}
trap cleanup EXIT
ssh-keygen -q -t ed25519 -N '' -f "$work/clientkey"
cargo build --workspace
RUSTFLAGS='-C target-feature=+crt-static' CARGO_BUILD_JOBS=1 cargo build --release \
  --target x86_64-unknown-linux-musl -p ruix-supervisor --bin steelman
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
tools_args=()
select_args=()
debugfs=debugfs
if [[ -n ${RUIX_IMAGE_TOOLS:-} ]]; then
  tools_args=(--tools "$RUIX_IMAGE_TOOLS")
  select_args=(--tools "$RUIX_IMAGE_TOOLS" --store "$store")
  tools_id=${RUIX_IMAGE_TOOLS#/ruix/store/}
  debugfs="$store/store/${tools_id%%/*}/bin/debugfs"
  debugfs="$store/store/$(readlink "$debugfs" | sed 's#^/ruix/store/##')"
  echo "image tools: $RUIX_IMAGE_TOOLS"
fi
make_manifest() {
python3 - "$work/manifest-$1.json" "$work/roots-$1.json" "$profile_id" "$work/clientkey.pub" "$1" <<'PY'
import json,sys
profile=sys.argv[3]
pub=open(sys.argv[4]).read()
name=sys.argv[5]
marker="RUIX_GENERATION_"+name.upper()
accounts={"root":{"uid":0,"gid":0,"home":"/root","shell":"/bin/sh"},"sshd":{"uid":74,"gid":74,"home":"/var/empty","shell":"/bin/sh"}}
if name=="second":
    # Generations differ in accounts, so rollback must switch /etc/passwd.
    accounts["operator"]={"uid":1000,"gid":1000,"home":"/home/operator","shell":"/bin/sh"}
manifest={"ir_version":1,"name":"phase5-"+name,"packages":[profile],"accounts":accounts,"static_files":{"/etc/ruix/revision":name+"\n","/etc/ruix/ssh/authorized_keys":pub,"/etc/ruix/ssh/sshd_config":"Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nUsePAM no\nSshdSessionPath /libexec/sshd-session\nSshdAuthPath /libexec/sshd-auth\n"},"activation":[],"services":{"shell":{"command":["/ruix/store/"+profile+"/bin/sh","-c","/bin/busybox mkdir -p /run/ruix /var/data; echo "+marker+" > /dev/console; echo "+marker+" > /run/ruix/generation-marker; exec /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0},"sshd":{"command":["/ruix/store/"+profile+"/bin/sh","-c","D=/etc/ruix/ssh; /ruix/store/"+profile+"/bin/busybox mkdir -p $D /run /var/empty; { /ruix/store/"+profile+"/bin/busybox ip link show eth0; /ruix/store/"+profile+"/bin/busybox ip addr show eth0; /ruix/store/"+profile+"/bin/busybox chown 0:0 /var/empty /var/empty; /bin/busybox chmod 755 /var/empty; if [ ! -e $D/ssh_host_ed25519_key ]; then /ruix/store/"+profile+"/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key && echo KEYGEN-OK || echo KEYGEN-FAILED; fi; LD_PRELOAD=/ruix/local/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -t -f $D/sshd_config && echo CONFIG-OK || echo CONFIG-FAILED; LD_PRELOAD=/ruix/local/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -D -e -f $D/sshd_config & echo SSHD-PID $!; } > $D/debug.log 2>&1; /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0}},"provenance":{"demo":"QEMU SSH via user networking; generated host key; generation marker "+marker}}
json.dump(manifest,open(sys.argv[1],'w'))
json.dump({profile:"/ruix/store/"+profile},open(sys.argv[2],'w'))
PY
}
make_manifest first
make_manifest second
gen1=$(target/debug/ruix system import "$work/manifest-first.json" --roots "$work/roots-first.json" --store "$store" | tail -n1)
gen2=$(target/debug/ruix system import "$work/manifest-second.json" --roots "$work/roots-second.json" --store "$store" | tail -n1)
target/debug/ruix image "$gen2" "$gen1" --store "$store" --kernel "$kernel" --busybox "$busybox" --init "${RUIX_QEMU_INIT:-target/x86_64-unknown-linux-musl/release/steelman}" --ssh-shim "$shim_path" --output "$image" --size-mib 1024 "${tools_args[@]}"
if [[ -e /dev/kvm ]]; then
  accel=(-enable-kvm -cpu host)
  timeout_s=180
  echo 'QEMU acceleration: KVM'
else
  accel=(-accel tcg,thread=multi -cpu max)
  timeout_s=600
  echo 'QEMU acceleration: TCG (no /dev/kvm)'
fi
boot_vm() {
  local label=$1 marker=$2 serial="$work/serial-$1.log"
  timeout --signal=TERM --kill-after=10 "${timeout_s}s" qemu-system-x86_64 \
    "${accel[@]}" -m 1024 -netdev user,id=net0,hostfwd=tcp::2222-:22 -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
    -display none -serial stdio -monitor none -no-reboot >"$serial" 2>&1 &
  local qemu_pid=$!
  active_qemu_pid=$qemu_pid
  local ssh_ok=0
  for attempt in $(seq 1 240); do
    local remote="test \"\$(/bin/busybox cat /etc/ruix/revision)\" = $label && test \"\$(/bin/busybox cat /run/ruix/generation-marker)\" = $marker"
    if [[ $label == first ]]; then
      remote+=" && test \"\$(/bin/busybox cat /var/data/fixture)\" = 'ruix phase5 mutable fixture v1' && test \"\$(/bin/busybox cat /run/ruix/generation-marker)\" != RUIX_GENERATION_SECOND"
      remote+=" && ! /bin/busybox grep -q '^operator:' /etc/passwd"
    else
      remote+=" && /bin/busybox grep -q '^operator:x:1000:' /etc/passwd"
    fi
    if ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o ConnectTimeout=2 \
      -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null root@127.0.0.1 \
      "$remote && echo RUIX_HOST_SSH_OK" >"$work/ssh-$label.out" 2>/dev/null; then
      grep -Fxq RUIX_HOST_SSH_OK "$work/ssh-$label.out" && { ssh_ok=1; break; }
    fi
    sleep 1
  done
  if [[ $ssh_ok != 1 ]]; then
    child=$(pgrep -P "$qemu_pid" || true)
    [[ -z $child ]] || kill -TERM "$child" 2>/dev/null || true
    kill "$qemu_pid" 2>/dev/null || true
    active_qemu_pid=
    echo "QEMU $label SSH/configuration assertion failed" >&2
    return 1
  fi
  echo "QEMU $label SSH and active configuration assertions passed"
  if [[ $label == second ]]; then
    ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o StrictHostKeyChecking=no \
      -o UserKnownHostsFile=/dev/null root@127.0.0.1 \
      "/bin/busybox mkdir -p /var/data && printf 'ruix phase5 mutable fixture v1\\n' > /var/data/fixture && /bin/busybox cat /var/data/fixture" >"$work/fixture.out"
    grep -Fxq 'ruix phase5 mutable fixture v1' "$work/fixture.out"
    echo 'mutable-data fixture creation assertion passed'
    ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o StrictHostKeyChecking=no \
      -o UserKnownHostsFile=/dev/null root@127.0.0.1 /bin/busybox sync
    target/debug/ruix image select "$image" "$gen1" "${select_args[@]}"
  fi
  ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null root@127.0.0.1 /bin/busybox sync
  child=$(pgrep -P "$qemu_pid" || true)
  [[ -z $child ]] || kill -TERM "$child" 2>/dev/null || true
  kill "$qemu_pid" 2>/dev/null || true
  wait "$qemu_pid" 2>/dev/null || true
  active_qemu_pid=
  grep -Fq 'initramfs: manifest discovered' "$serial"
  grep -Fq 'steelman: PID 1 loaded manifest' "$serial"
  grep -Eq 'steelman: [0-9]+ services started' "$serial"
  grep -Fq "$marker" "$serial"
  echo "QEMU $label serial assertions passed"
}
boot_vm second RUIX_GENERATION_SECOND
boot_vm first RUIX_GENERATION_FIRST
root_ext4="$work/root-part.ext4"
# The root partition's first sector, from the MBR's second entry.
root_start=$(od -An -tu4 -j470 -N4 "$image" | tr -d ' ')
dd if="$image" of="$root_ext4" bs=512 skip="$root_start" status=none
# The VM is stopped without unmounting, so the bitmaps may be stale:
# read in catastrophic (read-only, bitmap-ignoring) mode.
debugfs_cat() { "$debugfs" -c -R "cat $1" "$root_ext4" 2>/dev/null; }
[[ $(debugfs_cat /etc/ruix/revision) == first ]]
[[ $(debugfs_cat /var/data/fixture) == 'ruix phase5 mutable fixture v1' ]]
echo 'first-generation revision and persisted mutable-data fixture assertions passed via debugfs'
# The assembled store's seed inventory (Phase 7 R1: no host-system or
# local-file seeds).
target/debug/ruix seeds --inventory --store "$store" | tail -n1

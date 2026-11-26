#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source_store=/home/hermes/ruix-bootstrap/source-store
profile_id=n276jtuxghjukk2gqaivi7xvldvq3czzu2wkpgzfxlckevi35ncq-core-profile-out
kernel=/home/hermes/ruix-bootstrap/source-store/store/cxy4hqoi6r2gm2moa6suav7wam64hot353e7mxbbwrkvl7itu73q-linux-kernel-out
busybox=/home/hermes/ruix-bootstrap/source-store/store/5fzcq7z6pyrkpp2wgsdhcbztxejducdqsfubhaquh6mwbpuvhg3a-busybox-package-out
image=${RUIX_QEMU_IMAGE:-/tmp/ruix-phase5-rollback-run2.img}
shim=${RUIX_SETGROUPS_SHIM:-/home/hermes/ruix-bootstrap/demo-tools/setgroups-shim.so}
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
  --target x86_64-unknown-linux-musl -p ruix-supervisor --bin ruix-init
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
make_manifest() {
python3 - "$work/manifest-$1.json" "$work/roots-$1.json" "$profile_id" "$work/clientkey.pub" "$1" <<'PY'
import json,sys
profile=sys.argv[3]
pub=open(sys.argv[4]).read()
name=sys.argv[5]
marker="RUIX_GENERATION_"+name.upper()
manifest={"ir_version":1,"name":"phase5-"+name,"packages":[profile],"accounts":{"root":{"uid":0,"gid":0,"home":"/root","shell":"/bin/sh"},"sshd":{"uid":74,"gid":74,"home":"/var/empty","shell":"/bin/sh"}},"static_files":{"/etc/ruix/revision":name+"\n","/etc/ruix/ssh/authorized_keys":pub,"/etc/ruix/ssh/sshd_config":"Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nStrictModes no\nUsePAM no\nSshdSessionPath /libexec/sshd-session\n"},"activation":[],"services":{"shell":{"command":["/ruix/store/"+profile+"/bin/sh","-c","/bin/busybox mkdir -p /run/ruix /var/data; echo "+marker+" > /dev/console; echo "+marker+" > /run/ruix/generation-marker; exec /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0},"sshd":{"command":["/ruix/store/"+profile+"/bin/sh","-c","D=/etc/ruix/ssh; /ruix/store/"+profile+"/bin/busybox mkdir -p $D /run /var/empty; { /ruix/store/"+profile+"/bin/busybox ip link show eth0; /ruix/store/"+profile+"/bin/busybox ip addr show eth0; /ruix/store/"+profile+"/bin/busybox chown 0:0 /var/empty /var/empty; /bin/busybox chmod 755 /var/empty; if [ ! -e $D/ssh_host_ed25519_key ]; then /ruix/store/"+profile+"/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key && echo KEYGEN-OK || echo KEYGEN-FAILED; fi; LD_PRELOAD=/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -t -f $D/sshd_config && echo CONFIG-OK || echo CONFIG-FAILED; LD_PRELOAD=/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -D -e -f $D/sshd_config & echo SSHD-PID $!; } > $D/debug.log 2>&1; /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0}},"provenance":{"demo":"QEMU SSH via user networking; generated host key; generation marker "+marker}}
json.dump(manifest,open(sys.argv[1],'w'))
json.dump({profile:"/ruix/store/"+profile},open(sys.argv[2],'w'))
PY
}
make_manifest first
make_manifest second
gen1=$(target/debug/ruix system import "$work/manifest-first.json" --roots "$work/roots-first.json" --store "$store" | tail -n1)
gen2=$(target/debug/ruix system import "$work/manifest-second.json" --roots "$work/roots-second.json" --store "$store" | tail -n1)
test -r "$shim" || { echo "missing VM setgroups shim: $shim" >&2; exit 1; }
cp "$shim" "$work/setgroups-shim.so"
target/debug/ruix image "$gen2" "$gen1" --store "$store" --kernel "$kernel" --busybox "$busybox" --init "${RUIX_QEMU_INIT:-target/x86_64-unknown-linux-musl/release/ruix-init}" --ssh-shim "$shim" --output "$image" --size-mib 1024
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
    target/debug/ruix image select "$image" "$gen1"
  fi
  ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null root@127.0.0.1 /bin/busybox sync
  child=$(pgrep -P "$qemu_pid" || true)
  [[ -z $child ]] || kill -TERM "$child" 2>/dev/null || true
  kill "$qemu_pid" 2>/dev/null || true
  wait "$qemu_pid" 2>/dev/null || true
  active_qemu_pid=
  grep -Fq 'initramfs: manifest discovered' "$serial"
  grep -Fq 'ruix-init: PID 1 loaded manifest' "$serial"
  grep -Fq 'ruix-init: services started' "$serial"
  grep -Fq "$marker" "$serial"
  echo "QEMU $label serial assertions passed"
}
boot_vm second RUIX_GENERATION_SECOND
boot_vm first RUIX_GENERATION_FIRST
root_ext4="$work/root-part.ext4"
dd if="$image" of="$root_ext4" bs=512 skip=133120 status=none
debugfs_cat() { /sbin/debugfs -R "cat $1" "$root_ext4" 2>/dev/null; }
[[ $(debugfs_cat /etc/ruix/revision) == first ]]
[[ $(debugfs_cat /var/data/fixture) == 'ruix phase5 mutable fixture v1' ]]
echo 'first-generation revision and persisted mutable-data fixture assertions passed via debugfs'

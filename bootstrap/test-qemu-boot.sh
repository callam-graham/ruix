#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source_store=/home/hermes/ruix-bootstrap/source-store
profile_id=n276jtuxghjukk2gqaivi7xvldvq3czzu2wkpgzfxlckevi35ncq-core-profile-out
kernel=/home/hermes/ruix-bootstrap/source-store/store/cxy4hqoi6r2gm2moa6suav7wam64hot353e7mxbbwrkvl7itu73q-linux-kernel-out
busybox=/home/hermes/ruix-bootstrap/source-store/store/5fzcq7z6pyrkpp2wgsdhcbztxejducdqsfubhaquh6mwbpuvhg3a-busybox-package-out
image=${RUIX_QEMU_IMAGE:-/tmp/ruix-phase5-core.img}
shim=${RUIX_SETGROUPS_SHIM:-/home/hermes/ruix-bootstrap/demo-tools/setgroups-shim.so}
work=$(mktemp -d)
cleanup() {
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
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
python3 - "$work/manifest.json" "$work/roots.json" "$profile_id" "$work/clientkey.pub" <<'PY'
import json,sys
profile=sys.argv[3]
pub=open(sys.argv[4]).read()
manifest={"ir_version":1,"name":"phase5-ssh-qemu","packages":[profile],"accounts":{"root":{"uid":0,"gid":0,"home":"/root","shell":"/bin/sh"},"sshd":{"uid":74,"gid":74,"home":"/var/empty","shell":"/bin/sh"}},"static_files":{"/etc/ruix/ssh/authorized_keys":pub,"/etc/ruix/ssh/sshd_config":"Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nStrictModes no\nUsePAM no\nSshdSessionPath /libexec/sshd-session\n"},"activation":[],"services":{"shell":{"command":["/ruix/store/"+profile+"/bin/sh","-c","echo RUIX_SHELL_SERVICE_RAN >/dev/console; echo RUIX_SHELL_SERVICE_RAN > /etc/ruix/service-marker; exec /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0},"sshd":{"command":["/ruix/store/"+profile+"/bin/sh","-c","D=/etc/ruix/ssh; /ruix/store/"+profile+"/bin/busybox mkdir -p $D /run /var/empty; { /ruix/store/"+profile+"/bin/busybox ip link show eth0; /ruix/store/"+profile+"/bin/busybox ip addr show eth0; /ruix/store/"+profile+"/bin/busybox chown 0:0 /var/empty /var/empty; /bin/busybox chmod 755 /var/empty; /ruix/store/"+profile+"/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key && echo KEYGEN-OK || echo KEYGEN-FAILED; LD_PRELOAD=/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -t -f $D/sshd_config && echo CONFIG-OK || echo CONFIG-FAILED; LD_PRELOAD=/lib/setgroups-shim.so /ruix/store/"+profile+"/sbin/sshd -D -e -f $D/sshd_config & echo SSHD-PID $!; } > $D/debug.log 2>&1; /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0}},"provenance":{"demo":"QEMU SSH via user networking; generated host key; LD_PRELOAD setgroups shim for this unprivileged host VM"}}
json.dump(manifest,open(sys.argv[1],'w'))
json.dump({profile:"/ruix/store/"+profile},open(sys.argv[2],'w'))
PY
generation=$(target/debug/ruix system import "$work/manifest.json" --roots "$work/roots.json" --store "$store" | tail -n1)
generation_args=("$generation")
if [[ -n ${RUIX_GENERATIONS:-} ]]; then
  read -r -a generation_args <<<"$RUIX_GENERATIONS"
fi
test -r "$shim" || { echo "missing VM setgroups shim: $shim" >&2; exit 1; }
cp "$shim" "$work/setgroups-shim.so"
target/debug/ruix image "${generation_args[@]}" --store "$store" --kernel "$kernel" --busybox "$busybox" --init "${RUIX_QEMU_INIT:-target/x86_64-unknown-linux-musl/release/ruix-init}" --ssh-shim "$shim" --output "$image" --size-mib 1024
if [[ -e /dev/kvm ]]; then
  accel=(-enable-kvm -cpu host)
  timeout_s=180
  echo 'QEMU acceleration: KVM'
else
  accel=(-accel tcg,thread=multi -cpu max)
  timeout_s=600
  echo 'QEMU acceleration: TCG (no /dev/kvm)'
fi
set +e
timeout --signal=TERM --kill-after=10 "${timeout_s}s" qemu-system-x86_64 \
  "${accel[@]}" -m 1024 -netdev user,id=net0,hostfwd=tcp::2222-:22 -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
  -display none -serial stdio -monitor none -no-reboot >"$work/serial.log" 2>&1 &
qemu_pid=$!
set +e
for attempt in $(seq 1 120); do
  if ssh -p 2222 -i "$work/clientkey" -o BatchMode=yes -o ConnectTimeout=2 \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null root@127.0.0.1 \
    /bin/echo RUIX_HOST_SSH_OK >"$work/ssh.out" 2>/dev/null; then
    grep -Fxq RUIX_HOST_SSH_OK "$work/ssh.out" && { echo 'host SSH assertion passed'; break; }
  fi
  sleep 1
done
set -e
grep -Fxq RUIX_HOST_SSH_OK "$work/ssh.out" || { echo 'QEMU host SSH assertion failed' >&2; kill "$qemu_pid" 2>/dev/null || true; exit 1; }
set +e
wait "$qemu_pid"
qemu_rc=$?
set -e
cat "$work/serial.log"
for assertion in 'initramfs: manifest discovered' 'ruix-init: PID 1 loaded manifest' 'ruix-init: services started'; do
  if ! grep -Fq "$assertion" "$work/serial.log"; then
    echo "QEMU boot assertion missing: $assertion (qemu exit $qemu_rc)" >&2
    exit 1
  fi
done
# The shell service writes a marker file into the image root (its stdout is
# captured to per-service logs inside the VM, so read the marker with debugfs).
# The image is an MBR disk: the ext4 root partition starts after the 64 MiB
# FAT boot partition at sector 2048+131072; extract it and read the marker.
root_ext4="$work/root-part.ext4"
dd if="$image" of="$root_ext4" bs=512 skip=133120 status=none
if /sbin/debugfs -R 'cat /etc/ruix/service-marker' "$root_ext4" 2>/dev/null | grep -Fq RUIX_SHELL_SERVICE_RAN; then
  echo 'service marker verified via debugfs'
else
  echo 'QEMU boot assertion missing: shell service marker in image' >&2
  exit 1
fi

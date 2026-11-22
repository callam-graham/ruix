#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source_store=/home/hermes/ruix-bootstrap/source-store
profile_id=n276jtuxghjukk2gqaivi7xvldvq3czzu2wkpgzfxlckevi35ncq-core-profile-out
kernel=/home/hermes/ruix-bootstrap/source-store/store/cxy4hqoi6r2gm2moa6suav7wam64hot353e7mxbbwrkvl7itu73q-linux-kernel-out
busybox=/home/hermes/ruix-bootstrap/source-store/store/5fzcq7z6pyrkpp2wgsdhcbztxejducdqsfubhaquh6mwbpuvhg3a-busybox-package-out
image=${RUIX_QEMU_IMAGE:-/tmp/ruix-phase5-core.img}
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
cargo build --workspace
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
python3 - "$work/manifest.json" "$work/roots.json" "$profile_id" <<'PY'
import json,sys
profile=sys.argv[3]
manifest={"ir_version":1,"name":"phase5-core-qemu","packages":[profile],"accounts":{"root":{"uid":0,"gid":0,"home":"/root","shell":"/bin/sh"}},"static_files":{},"activation":[],"services":{"shell":{"command":["/ruix/store/"+profile+"/bin/sh","-c","echo RUIX_SHELL_SERVICE_RAN >/dev/console; exec /ruix/store/"+profile+"/bin/busybox sleep 600"],"environment":{},"requires":[],"user":"root","group":"root","restart_limit":0}},"provenance":{"demo":"first QEMU boot"}}
json.dump(manifest,open(sys.argv[1],'w'))
json.dump({profile:"/ruix/store/"+profile},open(sys.argv[2],'w'))
PY
generation=$(target/debug/ruix system import "$work/manifest.json" --roots "$work/roots.json" --store "$store" | tail -n1)
target/debug/ruix image "$generation" --store "$store" --kernel "$kernel" --busybox "$busybox" --init target/debug/ruix-init --output "$image" --size-mib 1024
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
  "${accel[@]}" -m 1024 -drive "file=$image,format=raw,if=ide" -boot c \
  -nographic -serial stdio -no-reboot 2>&1 | tee "$work/serial.log"
qemu_rc=${PIPESTATUS[0]}
set -e
for assertion in 'initramfs: manifest discovered' 'ruix-init: PID 1 loaded manifest' 'ruix-init: services started' 'RUIX_SHELL_SERVICE_RAN'; do
  if ! grep -Fq "$assertion" "$work/serial.log"; then
    echo "QEMU boot assertion missing: $assertion (qemu exit $qemu_rc)" >&2
    exit 1
  fi
done
echo "QEMU serial assertions passed (QEMU exit $qemu_rc; timeout shutdown is expected)."

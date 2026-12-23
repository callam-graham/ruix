#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 15 gate (and Phase 12's homelab checks), the homelab as an
# operating-system: the private ruix-homelab channel's homelab-system.scm
# (OpenSSH and can-you-hear-me's `cyhm serve`, as ruix service types) is
# built with `ruix system build` and booted in QEMU. Then:
# - cyhm runs as its own account (uid 950), sandboxed (no_new_privs, no
#   capabilities, read-only system), and waits for its token;
# - `ruix deploy --secrets` sends the token into the RAM-only
#   /run/secrets, readable only by cyhm; the host checks the HTTP API
#   (token refused and accepted, a transcript polished);
# - a configuration fix reaches the running system as a graft: a second
#   operating-system using the grafted profile, deployed over SSH and
#   switched live (sshd kept, cyhm replaced);
# - `ruix ctl reboot` stops the services, unmounts and remounts / read-only:
#   the root file system is clean, and the token is nowhere on the disk
#   image. After the reboot cyhm waits for its token again until it is
#   deployed; `ruix ctl poweroff` leaves the disk clean too.
# All SSH is post-quantum: ML-KEM key exchange and ssh-mldsa44-ed25519 host
# and client keys, through ruix's OpenSSH 10.6 (this host's may be older).
#
#   RUIX_SOURCE_STORE  a store holding the homelab channel's build
#                      (scheme/chains/homelab.scm) and the R2.12 system and
#                      R6 image tools (built or substituted); missing
#                      outputs are substituted
#   RUIX_HOMELAB       a checkout of the ruix-homelab channel
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_HOMELAB; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
homelab=$(realpath "$RUIX_HOMELAB")
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
qemu_pid=
cleanup() {
  [[ -z $qemu_pid ]] || { kill -TERM "$qemu_pid" 2>/dev/null; wait "$qemu_pid" 2>/dev/null; } || true
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  # Store files are hard links into RUIX_SOURCE_STORE: only directories
  # are made writable.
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

# ruix's OpenSSH 10.6 (post-quantum keys), run from the source store.
openssh=$(ls -d "$source_store"/store/*-openssh-10.6p2-out | head -n1)
musl=$(ls -d "$source_store"/store/*-musl-1.2.6-out | head -n1)
mkdir -p "$work/bin"
for program in ssh ssh-keygen; do
  cat > "$work/bin/$program" <<EOF
#!/bin/sh
exec "$RUIX_BWRAP" --ro-bind "$source_store/store" /ruix/store \\
  --ro-bind "$musl/lib/libc.so" /lib/ld-musl-x86_64.so.1 \\
  --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \\
  --bind "$work" "$work" --dev /dev --proc /proc --chdir "$work" --die-with-parent \\
  "/ruix/store/$(basename "$openssh")/bin/$program" "\$@"
EOF
  chmod +x "$work/bin/$program"
done
export PATH="$work/bin:$PATH"
ssh-keygen -q -t mldsa44-ed25519 -N '' -f "$work/clientkey"
deploy_pub=$("$ruix" substitute-key generate homelab-deploy-1 --secret-out "$work/deploykey")
token=$(head -c 24 /dev/urandom | base64 | tr -d '/+=' | head -c 32)
mkdir -p "$work/secrets/cyhm"
printf '%s\n' "$token" > "$work/secrets/cyhm/token"

# The homelab system, as the channel's scheme/systems/homelab.scm, with
# this run's keys and either service profile.
os_file() {  # name profile
  cat > "$work/$1.scm" <<EOF
(import "channel:ruix-homelab/scheme/lib/homelab-system.scm")
(operating-system
  (host-name "homelab")
  (timezone "UTC")
  (kernel "linux-6.12.121")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions homelab-definitions)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services (homelab-services "$2" (list "$(cat "$work/clientkey.pub")"))))
EOF
}
os_file first homelab-profile
os_file grafted homelab-profile-grafted
export RUIX_CHANNEL_PATH="ruix=$PWD:ruix-homelab=$homelab"
gen1=$("$ruix" system build "$work/first.scm" --store "$store" | tail -n1)
gen2=$("$ruix" system build "$work/grafted.scm" --store "$store" | tail -n1)
echo "generations: first $gen1 (homelab-profile), grafted $gen2 (homelab-profile-grafted)"
"$ruix" image "$gen1" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 1024

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
boot() {  # label
  qemu-system-x86_64 "${accel[@]}" -m 1024 \
    -netdev user,id=net0,hostfwd=tcp::2222-:22,hostfwd=tcp::18177-:8177 \
    -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
    -display none -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
  qemu_pid=$!
  for _ in $(seq 1 600); do vm true 2>/dev/null && break; sleep 1; done
  vm true || { echo "no SSH" >&2; tail -n 30 "$work/serial-$1.log" >&2; exit 1; }
}
# Stop the machine from inside and wait for QEMU to exit (-no-reboot).
stop() {  # poweroff|reboot label
  vm "/sbin/ruix ctl $1" || true
  for _ in $(seq 1 120); do kill -0 "$qemu_pid" 2>/dev/null || break; sleep 1; done
  if kill -0 "$qemu_pid" 2>/dev/null; then
    echo "the machine did not stop ($1)" >&2; tail -n 20 "$work/serial-$2.log" >&2; exit 1
  fi
  wait "$qemu_pid" 2>/dev/null || true
  qemu_pid=
  grep -q 'steelman: root file system remounted read-only' "$work/serial-$2.log" || {
    echo "steelman did not remount / read-only:" >&2; tail -n 20 "$work/serial-$2.log" >&2; exit 1; }
}
# The root file system's superblock: cleanly unmounted, journal empty.
root_clean() {
  python3 - "$image" <<'PY'
import struct, sys
disk = open(sys.argv[1], "rb")
mbr = disk.read(512)
# Partition 2 (the ext4 root): its start sector.
start = struct.unpack_from("<I", mbr, 446 + 16 + 8)[0]
disk.seek(start * 512 + 1024)
sb = disk.read(1024)
assert struct.unpack_from("<H", sb, 56)[0] == 0xEF53, "not ext4"
state = struct.unpack_from("<H", sb, 58)[0]
incompat = struct.unpack_from("<I", sb, 0x60)[0]
if not state & 1 or incompat & 0x4:
    sys.exit(f"root file system not clean: state {state:#x}, needs_recovery {bool(incompat & 4)}")
print("root file system clean (state valid, no journal recovery needed)")
PY
}
token_absent() {
  if grep -a -q -- "$token" "$image"; then echo "the token is on the disk image" >&2; exit 1; fi
  # Only generations hold system configuration in the store.
  if grep -r -q -- "$token" "$store"/store/*-generation 2>/dev/null; then echo "the token is in the store" >&2; exit 1; fi
}
api() {  # path [curl args...]
  local path=$1; shift
  curl -s --max-time 30 "$@" "http://127.0.0.1:18177$path" || true
}
up() {
  for _ in $(seq 1 90); do
    api /v1/health -H "Authorization: Bearer $token" | grep -q '"ok":true' && return
    sleep 1
  done
  echo "cyhm does not answer; its log and the service states:" >&2
  vm '/bin/busybox cat /var/log/ruix/cyhm.log; /sbin/ruix ctl status' >&2 || true
  exit 1
}
deploy() {  # generation
  "$ruix" deploy "$1" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix \
    --secrets "$work/secrets"
}
waits_for_token() {
  status=$(vm '/sbin/ruix ctl status')
  grep -q '^cyhm .*secret /run/secrets/cyhm/token is missing' <<<"$status" || {
    echo "cyhm should wait for its token: $status" >&2; exit 1; }
  grep -q '^sshd Running' <<<"$status"
}

boot first
waits_for_token
echo "first boot: sshd running; cyhm waits for its token (not in the image)"
deploy "$gen1" | tee "$work/deploy1.txt"
up
check=$(vm 'set -e
  for p in /proc/[0-9]*; do
    case "$(/bin/busybox readlink $p/exe)" in */bin/cyhm) pid=${p#/proc/};; esac
  done
  /bin/busybox grep -E "^(Uid|NoNewPrivs|CapEff|CapBnd):" /proc/$pid/status
  echo "token $(/bin/busybox ls -lnd /run/secrets/cyhm/token)"
  echo "secrets $(/bin/busybox ls -lnd /run/secrets/cyhm)"
  echo "state $(/bin/busybox ls -lnd /var/lib/cyhm)"
  /bin/busybox grep " /run/secrets " /proc/mounts
  /bin/busybox grep "^cyhm:" /etc/passwd
  echo "hostname $(/bin/busybox hostname)"
  if /bin/busybox grep -r -l -F -f /run/secrets/cyhm/token /etc /var 2>/dev/null; then echo token-copied; fi')
echo "$check"
for expected in "Uid:[[:space:]]*950[[:space:]]" "NoNewPrivs:.*1" "CapEff:.*0000000000000000" "CapBnd:.*0000000000000000" \
    "token -r-------- *1 950 *950 " "secrets drwx--x--x *[0-9]* 0 *0 " "state drwx------ *[0-9]* 950 *950 " "ramfs" "cyhm:x:950:950:" "hostname homelab"; do
  grep -q "$expected" <<<"$check" || { echo "expected '$expected'" >&2; exit 1; }
done
! grep -q token-copied <<<"$check"
echo "first: cyhm runs as cyhm (uid 950) with no_new_privs and no capabilities; its token is"
echo "       /run/secrets/cyhm/token (ramfs, mode 400, owner cyhm) and nowhere under /etc or /var"
code=$(api /v1/polish -o /dev/null -w '%{http_code}' -X POST -d hi)
[[ $code == 401 ]] || { echo "no token: HTTP $code" >&2; exit 1; }
code=$(api /v1/polish -o /dev/null -w '%{http_code}' -X POST -H "Authorization: Bearer wrong-token-0123456789" -d hi)
[[ $code == 401 ]] || { echo "wrong token: HTTP $code" >&2; exit 1; }
reply=$(api /v1/polish -X POST -H "Authorization: Bearer $token" --data-binary "hello from the homelab")
grep -q '"text":"hello from the homelab"' <<<"$reply" || { echo "polish: $reply" >&2; exit 1; }
echo "first: 401 without the token or with a wrong one; POST /v1/polish -> $reply"
reply=$(api "/v1/polish?profile=raw-gpu" -X POST -H "Authorization: Bearer $token" -d x)
grep -q 'unknown profile' <<<"$reply" || { echo "raw-gpu before the graft: $reply" >&2; exit 1; }

# The configuration fix, as a graft of the service profile.
deploy "$gen2" | tee "$work/deploy2.txt"
grep -q "kept=[a-z0-9,-]*sshd[a-z0-9,-]* stopped=cyhm started=cyhm" "$work/deploy2.txt"
up
reply=$(api "/v1/polish?profile=raw-gpu" -X POST -H "Authorization: Bearer $token" --data-binary "grafted")
grep -q '"profile":"raw-gpu"' <<<"$reply" || { echo "raw-gpu after the graft: $reply" >&2; exit 1; }
echo "grafted: deployed live (sshd kept, cyhm replaced); configuration 1.1's raw-gpu answers"
"$ruix" system describe "$gen2" --store "$store" > "$work/describe.txt"
grep -q -- "-cyhm-config-1.0-out -> /ruix/store/.*-cyhm-config-1.1-out" "$work/describe.txt"
vm '/sbin/ruix ctl restart cyhm' | grep -q '^ok'
up
echo "grafted: ruix ctl restart cyhm"

stop reboot first
root_clean
token_absent
echo "reboot: services stopped, / remounted read-only; the token is not on the disk or in the store"
boot second
waits_for_token
deploy "$gen2" > "$work/deploy3.txt"
up
echo "after the reboot: cyhm waited for its token, and serves once it is deployed again"
stop poweroff second
root_clean
token_absent
echo "Phase 15 homelab gate passed"

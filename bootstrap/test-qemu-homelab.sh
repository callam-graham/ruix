#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 12 gate, homelab services and grafts: a QEMU machine runs
# can-you-hear-me's `cyhm serve` as a ruix service, from the ruix channel's
# cyhm package (built on the source-built Rust) and the private
# ruix-homelab channel's configuration and service profile. The
# host checks its HTTP API (token refused and accepted, a transcript
# polished). Then a configuration fix reaches the running system as a
# graft: the service profile is rewritten onto cyhm-config-1.1 without
# being rebuilt, deployed over SSH and switched live; the fix's new profile
# answers, and `ruix system describe` shows the graft.
#
#   RUIX_SOURCE_STORE  a store holding the homelab channel's build
#                      (scheme/chains/homelab.scm) and the R2.12 system
#                      and R6 image tools (built or substituted)
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_HOMELAB_PROFILE and RUIX_HOMELAB_GRAFTED (the two profile
# outputs, when the store holds several), RUIX_QEMU_INIT, RUIX_QEMU_RUIX
# (else built here; the static
# ruix needs x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
# The one store object matching a pattern (ambiguity is an error).
one() {
  local m; m=$(cd "$source_store/store" && ls -d $1 2>/dev/null)
  [[ -n $m ]] || { echo "no $1 in $source_store" >&2; exit 2; }
  [[ $(wc -l <<<"$m") == 1 ]] || { echo "several $1 in $source_store; set the RUIX_HOMELAB_* paths" >&2; exit 2; }
  echo "$m"
}
# A store hash (52 characters) then the name: not full-core-profile.
hash=$(printf '?%.0s' $(seq 52))
core=$(one "$hash-core-profile-out")
kernel_obj=$(one '*-linux-6.12.121-out')
busybox_obj=$(one '*-busybox-1.38.0-out')
shim_obj=$(one '*-setgroups-shim-out')
tools=$(one '*-image-tools-profile-out')
profile1=${RUIX_HOMELAB_PROFILE:-$(one '*-homelab-profile-out')}
profile1=${profile1#/ruix/store/}
profile2=${RUIX_HOMELAB_GRAFTED:-$(one '*-homelab-profile-grafted-out')}
profile2=${profile2#/ruix/store/}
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
ruix=target/debug/ruix
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"
ssh-keygen -q -t ed25519 -N '' -f "$work/clientkey"
deploy_pub=$("$ruix" substitute-key generate homelab-deploy-1 --secret-out "$work/deploykey")
token=$(head -c 24 /dev/urandom | base64 | tr -d '/+=' | head -c 32)

make_generation() {  # name homelab-profile
  python3 - "$work/manifest-$1.json" "$work/roots-$1.json" "$core" "$2" "$work/clientkey.pub" "$1" \
    "$deploy_pub" "$token" "$kernel_obj" "$busybox_obj" "$shim_obj" "$tools" <<'PY'
import json, sys
out, roots, core, homelab, pub_file, name, deploy_pub, token, kernel, busybox, shim, tools = sys.argv[1:]
pub = open(pub_file).read()
p = "/ruix/store/" + core
h = "/ruix/store/" + homelab
bb = p + "/bin/busybox"
sshd = (f"D=/etc/ruix/ssh; {bb} mkdir -p $D /run /var/empty; "
        f"{bb} chown 0:0 /var/empty; {bb} chmod 755 /var/empty; "
        f"[ -e $D/ssh_host_ed25519_key ] || {p}/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key; "
        f"LD_PRELOAD=/ruix/local/lib/setgroups-shim.so exec {p}/sbin/sshd -D -e -f $D/sshd_config")
manifest = {
    "ir_version": 1, "name": "homelab-" + name,
    "packages": [core, homelab, kernel, busybox, shim, tools],
    "accounts": {"root": {"uid": 0, "gid": 0, "home": "/root", "shell": "/bin/sh"},
                 "sshd": {"uid": 74, "gid": 74, "home": "/var/empty", "shell": "/bin/sh"}},
    "static_files": {
        "/etc/ruix/revision": name + "\n",
        "/etc/ruix/authorized-keys": deploy_pub + "\n",
        # The API token: a static file. Not yet secret (it is copied into
        # the store and written world-readable; Phase 15 fixes that).
        "/etc/cyhm/server.token": token + "\n",
        "/etc/ruix/ssh/authorized_keys": pub,
        "/etc/ruix/ssh/sshd_config": "Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nUsePAM no\nSshdSessionPath /libexec/sshd-session\nSshdAuthPath /libexec/sshd-auth\n",
    },
    "activation": [],
    "services": {
        "sshd": {"command": [p + "/bin/sh", "-c", sshd], "environment": {}, "requires": [],
                 "user": "root", "group": "root", "restart_limit": 3},
        "cyhm": {"command": [h + "/bin/cyhm", "--config", h + "/etc/cyhm/config.toml", "serve"],
                 "environment": {"HOME": "/var/lib/cyhm",
                                 "SSL_CERT_FILE": h + "/etc/ssl/certs/ca-certificates.crt"},
                 "requires": [],
                 "user": "root", "group": "root", "restart_limit": 3},
    },
    "provenance": {"demo": "Phase 12 homelab gate", "profile": core,
                   "kernel": f"/ruix/store/{kernel}/bzImage",
                   "initrd-busybox": f"/ruix/store/{busybox}/bin/busybox",
                   "image-tools": f"/ruix/store/{tools}",
                   "ssh-shim": f"/ruix/store/{shim}/setgroups-shim.so"},
}
json.dump(manifest, open(out, "w"))
json.dump({k: "/ruix/store/" + k for k in manifest["packages"]}, open(roots, "w"))
PY
  "$ruix" system import "$work/manifest-$1.json" --roots "$work/roots-$1.json" --store "$store" | tail -n1
}
gen1=$(make_generation first "$profile1")
gen2=$(make_generation grafted "$profile2")
echo "generations: first $gen1 (homelab-profile), grafted $gen2 (homelab-profile-grafted)"
# Boot files come from the generation's provenance.
"$ruix" image "$gen1" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 1024

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
qemu-system-x86_64 "${accel[@]}" -m 1024 \
  -netdev user,id=net0,hostfwd=tcp::2222-:22,hostfwd=tcp::18177-:8177 \
  -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
  -display none -serial "file:$work/serial.log" -monitor none -no-reboot &
qemu_pid=$!
for _ in $(seq 1 600); do vm true 2>/dev/null && break; sleep 1; done
vm true || { echo "no SSH" >&2; tail -n 30 "$work/serial.log" >&2; exit 1; }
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
  vm '/bin/busybox cat /var/log/ruix/cyhm.log; /sbin/ruix ctl --socket /run/ruix/ctl.sock status' >&2 || true
  tail -n 20 "$work/serial.log" >&2
  exit 1
}
up
echo "first: cyhm serve up: $(api /v1/health -H "Authorization: Bearer $token")"
code=$(api /v1/polish -o /dev/null -w '%{http_code}' -X POST -d hi)
[[ $code == 401 ]] || { echo "no token: HTTP $code" >&2; exit 1; }
code=$(api /v1/polish -o /dev/null -w '%{http_code}' -X POST -H "Authorization: Bearer wrong-token-0123456789" -d hi)
[[ $code == 401 ]] || { echo "wrong token: HTTP $code" >&2; exit 1; }
echo "first: requests without the token, or with a wrong one, get 401"
reply=$(api /v1/polish -X POST -H "Authorization: Bearer $token" --data-binary "hello from the homelab")
grep -q '"text":"hello from the homelab"' <<<"$reply" || { echo "polish: $reply" >&2; exit 1; }
echo "first: POST /v1/polish -> $reply"
reply=$(api "/v1/polish?profile=raw-gpu" -X POST -H "Authorization: Bearer $token" -d x)
grep -q 'unknown profile' <<<"$reply" || { echo "raw-gpu before the graft: $reply" >&2; exit 1; }
echo "first: configuration 1.0 has no raw-gpu profile ($reply)"

# The configuration fix, as a graft of the service profile.
"$ruix" deploy "$gen2" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
  --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
  --ssh-option LogLevel=ERROR --secret-key "$work/deploykey" --store "$store" \
  --remote-ruix /sbin/ruix | tee "$work/deploy.txt"
grep -q "kept=sshd stopped=cyhm started=cyhm" "$work/deploy.txt"
up
reply=$(api "/v1/polish?profile=raw-gpu" -X POST -H "Authorization: Bearer $token" --data-binary "grafted")
grep -q '"profile":"raw-gpu"' <<<"$reply" || { echo "raw-gpu after the graft: $reply" >&2; exit 1; }
echo "grafted: deployed live (sshd kept, cyhm replaced); configuration 1.1's raw-gpu answers: $reply"
"$ruix" system describe "$gen2" --store "$store" | tee "$work/describe.txt"
grep -q "graft /ruix/store/$profile2" "$work/describe.txt"
grep -q -- "-cyhm-config-1.0-out -> /ruix/store/.*-cyhm-config-1.1-out" "$work/describe.txt"
echo "Phase 12 homelab gate passed"

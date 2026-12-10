#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 11 gate, the shared store, with Phase 14's unprivileged daemon: a
# QEMU machine starts `ruix daemon` as root, which hands the store to the
# `ruix-daemon` account and serves as that account (keeping only a root
# helper for per-user directories), and two unprivileged users (alice,
# bob) install the same package through it. Checks: the output is built once and stored once; profiles
# live in the users' own per-user directories and run natively from the
# store; users cannot write the store or open it directly; substitutes
# planted by a user in a server root trusts (unsigned, or signed by a key
# root does not trust) are refused and the daemon builds instead; and
# `ruix gc` keeps both users' profile generations.
#
# Inputs as for bootstrap/test-qemu-live.sh (RUIX_SOURCE_STORE,
# RUIX_PROFILE, RUIX_KERNEL, RUIX_BUSYBOX, RUIX_SETGROUPS_SHIM,
# RUIX_QEMU_IMAGE, optional RUIX_IMAGE_TOOLS, RUIX_QEMU_INIT, RUIX_QEMU_RUIX).
# Needs rustc (the test package is a static program) and python3.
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
work=$(mktemp -d)
qemu_pid=
http_pid=
cleanup() {
  [[ -z $qemu_pid ]] || { kill -TERM "$qemu_pid" 2>/dev/null; wait "$qemu_pid" 2>/dev/null; } || true
  [[ -z $http_pid ]] || kill "$http_pid" 2>/dev/null || true
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  # Store files are hard links into RUIX_SOURCE_STORE: only directories
  # are made writable.
  for s in "$work/store/store" "$work/host/store"; do
    [[ -d $s ]] && find "$s" -type d -exec chmod u+rwx {} +
  done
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
root_pub=$("$ruix" substitute-key generate root-trusted-1 --secret-out "$work/rootkey")
"$ruix" substitute-key generate mallory-1 --secret-out "$work/mallorykey" > /dev/null

# The test package: a static program in a tarball served from the host
# (the guest reaches the host's loopback at 10.0.2.2).
mkdir -p "$work/http" "$work/pkg/bin" "$work/pkg/share/probe"
rustc --edition=2024 -C target-feature=+crt-static -C opt-level=1 tests/fixtures/probe.rs -o "$work/pkg/bin/probe"
echo "hello from the shared store" > "$work/pkg/share/probe/greeting"
tar -C "$work/pkg" --sort=name --mtime=@1 --owner=0 --group=0 -cf "$work/http/greeter.tar" bin share
hash=$(sha256sum "$work/http/greeter.tar" | cut -d' ' -f1)
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/http" >/dev/null 2>&1 &
http_pid=$!
module() {  # host-or-guest-address
  printf '(module (declarations (source "greeter.tar" "%s" (list "http://%s:%s/greeter.tar") "binary")\n  (unpack "greeter" "x86_64-unknown-linux-gnu" "greeter.tar" "tar"))\n (root "greeter" "out"))\n' \
    "$hash" "$1" "$port"
}
module 10.0.2.2 > "$work/greeter.scm"
module 127.0.0.1 > "$work/greeter-host.scm"
# Mallory's substitutes for the package's output path (source URLs are not
# part of the derivation, so the host computes the same path): signed by
# her own key, and with the signature removed.
for _ in $(seq 50); do curl -fs "http://127.0.0.1:$port/greeter.tar" -o /dev/null && break; sleep 0.1; done
mkdir -p "$work/host"
out=$("$ruix" build "$work/greeter-host.scm" --store "$work/host" --no-substitutes | tail -n1)
"$ruix" publish "$out" --secret-key "$work/mallorykey" --to "$work/planted/signed" --store "$work/host" > /dev/null
mkdir -p "$work/planted/unsigned"
cp "$work/planted/signed"/* "$work/planted/unsigned/"
info=$(basename "$out").info
grep -v '^signature:' "$work/planted/signed/$info" > "$work/planted/unsigned/$info"

python3 - "$work/manifest.json" "$work/roots.json" "$profile" "$work/clientkey.pub" "$root_pub" <<'PY'
import json, sys
out, roots, profile, pub_file, root_pub = sys.argv[1:]
pub = open(pub_file).read()
p = "/ruix/store/" + profile
bb = p + "/bin/busybox"
sshd = (f"D=/etc/ruix/ssh; {bb} mkdir -p $D /run /var/empty; "
        f"{bb} chown 0:0 /var/empty; {bb} chmod 755 /var/empty; "
        f"[ -e $D/ssh_host_ed25519_key ] || {p}/bin/ssh-keygen -q -t ed25519 -N '' -f $D/ssh_host_ed25519_key; "
        f"LD_PRELOAD=/ruix/local/lib/setgroups-shim.so exec {p}/sbin/sshd -D -e -f $D/sshd_config")
def user(uid):
    return {"uid": uid, "gid": uid, "home": "/home/" + {1000: "alice", 1001: "bob"}[uid], "shell": "/bin/sh"}
manifest = {
    "ir_version": 1, "name": "daemon-gate", "packages": [profile],
    "accounts": {"root": {"uid": 0, "gid": 0, "home": "/root", "shell": "/bin/sh"},
                 "sshd": {"uid": 74, "gid": 74, "home": "/var/empty", "shell": "/bin/sh"},
                 "ruix-daemon": {"uid": 980, "gid": 980, "home": "/var/empty", "shell": "/bin/sh"},
                 "alice": user(1000), "bob": user(1001)},
    "static_files": {
        # Root trusts one key, for two servers any user can write to.
        "/etc/ruix/substitutes": f"[substitutes]\nurl = file:///var/substitutes/unsigned\nurl = file:///var/substitutes/signed\ntrusted-key = {root_pub}\n",
        "/etc/ruix/ssh/authorized_keys": pub,
        "/etc/ruix/ssh/sshd_config": "Port 22\nListenAddress 0.0.0.0\nHostKey /etc/ruix/ssh/ssh_host_ed25519_key\nPidFile /run/sshd.pid\nAuthorizedKeysFile /etc/ruix/ssh/authorized_keys\nPermitRootLogin yes\nPasswordAuthentication no\nPubkeyAuthentication yes\nUsePAM no\nSshdSessionPath /libexec/sshd-session\nSshdAuthPath /libexec/sshd-auth\n",
    },
    "activation": [],
    "services": {
        "sshd": {"command": [p + "/bin/sh", "-c", sshd],
                 "environment": {}, "requires": [], "user": "root", "group": "root", "restart_limit": 3},
        "daemon": {"command": [p + "/bin/sh", "-c",
                               f"{bb} mkdir -p /var/substitutes/unsigned /var/substitutes/signed; "
                               f"{bb} chmod 1777 /var/substitutes /var/substitutes/unsigned /var/substitutes/signed; "
                               "exec /sbin/ruix daemon"],
                   "environment": {}, "requires": [], "user": "root", "group": "root", "restart_limit": 3},
    },
    "provenance": {"demo": "Phase 11 shared store gate"},
}
json.dump(manifest, open(out, "w"))
json.dump({profile: p}, open(roots, "w"))
PY
gen=$("$ruix" system import "$work/manifest.json" --roots "$work/roots.json" --store "$store" | tail -n1)
tools_args=()
[[ -z ${RUIX_IMAGE_TOOLS:-} ]] || tools_args=(--tools "$RUIX_IMAGE_TOOLS")
"$ruix" image "$gen" --store "$store" --kernel "$kernel" --busybox "$busybox" \
  --init "$init" --ruix "$machine_ruix" --ssh-shim "$shim_path" --output "$image" \
  --size-mib 1024 "${tools_args[@]}"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
as() {  # user command...
  local user=$1; shift
  vm "/bin/busybox su -s /bin/sh $user -c 'cd /home/$user && HOME=/home/$user $*'"
}
qemu-system-x86_64 "${accel[@]}" -m 1024 -netdev user,id=net0,hostfwd=tcp::2222-:22 \
  -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide" -boot c \
  -display none -serial "file:$work/serial.log" -monitor none -no-reboot &
qemu_pid=$!
for _ in $(seq 1 600); do vm true 2>/dev/null && break; sleep 1; done
vm true || { echo "no SSH" >&2; tail -n 30 "$work/serial.log" >&2; exit 1; }
for _ in $(seq 1 60); do vm '/bin/busybox test -S /ruix/var/daemon.sock' && break; sleep 1; done
echo "machine up; daemon listening"

# The daemon serves as ruix-daemon; only its helper stays root.
uids=$(vm 'for d in /proc/[0-9]*; do
  if /bin/busybox tr "\0" " " < $d/cmdline 2>/dev/null | /bin/busybox grep -q "^/sbin/ruix daemon"; then
    /bin/busybox awk "/^Uid:/ {print \$2}" $d/status; fi; done | /bin/busybox sort -n | /bin/busybox tr "\n" " "')
[[ $uids == "0 980 " ]] || { echo "daemon processes run as uids: $uids" >&2; exit 1; }
store_owner=$(vm "set -- \$(/bin/busybox ls -ld /ruix/store); echo \$3")
[[ $store_owner == ruix-daemon ]] || { echo "/ruix/store owned by $store_owner" >&2; exit 1; }
echo "daemon serves as ruix-daemon (uid 980), which owns /ruix/store; its helper is the only root process"

# Mallory (alice here) plants substitutes in root's world-writable servers.
for kind in unsigned signed; do
  for f in "$work/planted/$kind"/*; do
    as alice "/bin/busybox cat > /var/substitutes/$kind/$(basename "$f")" < "$f"
  done
done
as alice "/bin/busybox cat > /home/alice/greeter.scm" < "$work/greeter.scm"
as bob "/bin/busybox cat > /home/bob/greeter.scm" < "$work/greeter.scm"

as alice '/sbin/ruix install /home/alice/greeter.scm' > "$work/alice.out" 2> "$work/alice.err" \
  || { cat "$work/alice.err" >&2; exit 1; }
grep -q 'built 1, substituted 0' "$work/alice.err" || { cat "$work/alice.err" >&2; exit 1; }
echo "alice: $(grep -o 'built 1, substituted 0, reused [0-9]*' "$work/alice.err") (planted substitutes refused)"
vm '/bin/busybox cat /var/log/ruix/daemon.log' > "$work/daemon.log"
grep -E 'no valid signature|not signed|signature' "$work/daemon.log" | sed 's/^/daemon: /' | head -n 4
as bob '/sbin/ruix install /home/bob/greeter.scm' > "$work/bob.out" 2> "$work/bob.err" \
  || { cat "$work/bob.err" >&2; exit 1; }
grep -q 'built 0, substituted 0, reused 1' "$work/bob.err" || { cat "$work/bob.err" >&2; exit 1; }
echo "bob: built 0, substituted 0, reused 1"
copies=$(vm '/bin/busybox ls -d /ruix/store/*-greeter-out | /bin/busybox wc -l')
[[ $copies == 1 ]] || { echo "greeter stored $copies times" >&2; exit 1; }
built_owner=$(vm "set -- \$(/bin/busybox ls -ld /ruix/store/*-greeter-out); echo \$3")
[[ $built_owner == ruix-daemon ]] || { echo "greeter output owned by $built_owner" >&2; exit 1; }
echo "the download, unpacking and registration ran as ruix-daemon (the output is its own)"
vm '/sbin/ruix processes' | sed 's/^/processes: /'
for user in alice bob; do
  owner=$(vm "set -- \$(/bin/busybox ls -ld /ruix/var/profiles/per-user/$user); echo \$3")
  [[ $owner == "$user" ]] || { echo "per-user directory of $user owned by $owner" >&2; exit 1; }
  greeting=$(as "$user" "/ruix/var/profiles/per-user/$user/default/current/bin/probe greet")
  [[ $greeting == "hello from the shared store" ]] || { echo "$user: $greeting" >&2; exit 1; }
done
echo "greeter stored once; alice and bob each run it from their own profile (/ruix/var/profiles/per-user/<user>)"

# Users cannot write the store or open it themselves.
if as alice '/bin/busybox touch /ruix/store/planted' 2>/dev/null; then
  echo "alice wrote to the store" >&2; exit 1
fi
if as alice '/sbin/ruix install --store /ruix /home/alice/greeter.scm' > /dev/null 2>&1; then
  echo "alice opened the system store directly" >&2; exit 1
fi
if as alice '/sbin/ruix install /home/alice/greeter.scm --substitute-urls file:///var/substitutes/signed --trusted-keys /dev/null' > /dev/null 2> "$work/subst.err"; then
  echo "alice chose substitutes for the daemon" >&2; exit 1
fi
grep -q "root's substitutes" "$work/subst.err"
echo "alice cannot write /ruix/store, open the store directly, or choose the daemon's substitutes"

# Root cannot write the daemon's store directly; its changes go through
# the daemon (GC below).
vm '/bin/busybox cat > /root/greeter.scm' < "$work/greeter.scm"
if vm '/sbin/ruix build /root/greeter.scm --store /ruix --no-substitutes' 2> "$work/rootwrite.err"; then
  echo "root built into the daemon's store directly" >&2; exit 1
fi
grep -q "through its daemon" "$work/rootwrite.err" || { cat "$work/rootwrite.err" >&2; exit 1; }
echo "root cannot write the daemon's store directly"

# GC (through the daemon) keeps both users' generations.
vm '/sbin/ruix gc --store /ruix' > "$work/gc.out"
for user in alice bob; do
  greeting=$(as "$user" "/ruix/var/profiles/per-user/$user/default/current/bin/probe greet")
  [[ $greeting == "hello from the shared store" ]] || { echo "$user after gc: $greeting" >&2; exit 1; }
done
vm '/sbin/ruix root list --store /ruix' | sed 's/^/root: /'
echo "gc collected $(wc -l < "$work/gc.out") object(s); both profiles still run"
echo "Phase 11 shared-store gate passed"

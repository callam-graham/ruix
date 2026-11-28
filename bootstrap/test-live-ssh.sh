#!/usr/bin/env bash
# Staged Phase 3 demonstration. Run after prepare-full-core-profile.sh.
set -euo pipefail
if [[ $# -ne 2 ]]; then
  echo "usage: $0 STORE_DIR PROFILE_LOGICAL_PATH" >&2
  exit 2
fi
store_dir=$(realpath "$1")
profile=$2
# Demo-only trust exception: a no-op setgroups() preload for unprivileged sshd
# (build it with bootstrap/build-setgroups-shim.sh).
shim=${RUIX_SETGROUPS_SHIM:?set RUIX_SETGROUPS_SHIM to the setgroups shim .so (bootstrap/build-setgroups-shim.sh)}
shim=$(realpath "$shim")
[[ -r "$shim" ]] || { echo "setgroups shim not readable: $shim" >&2; exit 2; }
cd "$(dirname "$0")/.."
[[ "$profile" == /ruix/store/* ]] || { echo "invalid logical profile path" >&2; exit 2; }
command -v bwrap >/dev/null || { echo "bwrap is required for the isolated SSH demonstration" >&2; exit 77; }
profile_backing="$store_dir${profile#/ruix}"
[[ -d "$profile_backing" ]] || { echo "profile not found: $profile_backing" >&2; exit 2; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf 'root:x:0:0:root:/root:/bin/sh\nsshd:x:0:0:sshd privsep:/tmp/sshd:/nonexistent\n' > "$tmp/passwd"
closure=$(target/debug/ruix closure "$profile" --store "$store_dir")
args=(--unshare-all --uid 0 --gid 0 --cap-add ALL --die-with-parent --dev /dev --proc /proc
  --dir /tmp --dir /ruix --dir /ruix/store --dir /etc
  --ro-bind "$tmp/passwd" /etc/passwd)
while IFS= read -r logical; do
  [[ -n "$logical" ]] && args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done <<< "$closure"
args+=(--ro-bind "$profile_backing/bin" /bin --ro-bind "$profile_backing/lib" /lib
  --ro-bind "$profile_backing/sbin" /sbin --ro-bind "$profile_backing/libexec" /libexec
  --ro-bind "$shim" /tmp/setgroups-shim.so)
bwrap "${args[@]}" -- /bin/sh -eu -c '
  /bin/busybox mkdir -p /tmp/sshd /var/empty
  /bin/busybox chmod 755 /var/empty
  /bin/ssh-keygen -q -t ed25519 -N "" -f /tmp/sshd/hostkey
  /bin/ssh-keygen -q -t ed25519 -N "" -f /tmp/sshd/clientkey
  /bin/busybox cp /tmp/sshd/clientkey.pub /tmp/sshd/authorized_keys
  /bin/busybox cat > /tmp/sshd/sshd_config <<EOF
Port 2222
ListenAddress 127.0.0.1
HostKey /tmp/sshd/hostkey
PidFile /tmp/sshd/pid
AuthorizedKeysFile /tmp/sshd/authorized_keys
PermitRootLogin yes
PasswordAuthentication no
PubkeyAuthentication yes
StrictModes no
SshdSessionPath /libexec/sshd-session
EOF
  LD_PRELOAD=/tmp/setgroups-shim.so /sbin/sshd -D -e -f /tmp/sshd/sshd_config >/tmp/sshd/log 2>&1 &
  server=$!
  trap "/bin/busybox kill $server 2>/dev/null || true" EXIT
  /bin/busybox sleep 0.5
  result=$(/bin/ssh -p 2222 -i /tmp/sshd/clientkey \
    -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    root@127.0.0.1 /bin/echo ruix-live-ssh-ok)
  [ "$result" = ruix-live-ssh-ok ] || { echo "unexpected SSH output: $result" >&2; exit 1; }
  echo "$result"
' 

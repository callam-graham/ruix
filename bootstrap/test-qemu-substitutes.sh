#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 25 gate, local substitutes: a QEMU build host (the server kernel)
# runs ruix's daemon and the substitute server
# (scheme/lib/services/ruix.scm), signing with its own key, a secret sent
# by `ruix deploy --secrets`. This host is the other machine: from an
# empty store,
# - with the build host's public key, `ruix build` of nftables substitutes
#   it and its closure from the build host and builds nothing;
# - with another key, the same build accepts none of them (no valid
#   signature) and falls back to building.
# Module loading on the build host is locked (kernel-module-lock-service-type).
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, nftables-1.1.7 and
#                      bubblewrap-0.13.1 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 here
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
pid=
cleanup() {
  [[ -n $pid ]] && { kill -TERM "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; } || true
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
  for s in "$work/store" "$work/client" "$work/client-untrusted"; do
    [[ -d "$s/store" ]] && find "$s/store" -type d -exec chmod u+rwx {} +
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
ruix=$PWD/target/debug/ruix
mkdir -p "$work/store/staging"
cp -al "$source_store/store" "$work/store/store"
cp "$source_store/metadata.sqlite" "$work/store/metadata.sqlite"
printf 'ruix-store-v1\n' > "$work/store/.ruix-store-v1"
store="$work/store"

pick() { ls -d "$source_store"/store/*-"$1"-out | head -n1; }
openssh=$(pick openssh-10.6p2)
musl=$(pick musl-1.2.6)
mkdir -p "$work/bin"
for program in "$openssh/bin/ssh" "$openssh/bin/ssh-keygen"; do
  cat > "$work/bin/$(basename "$program")" <<EOF
#!/bin/sh
exec "$RUIX_BWRAP" --ro-bind "$source_store/store" /ruix/store \\
  --ro-bind "$musl/lib/libc.so" /lib/ld-musl-x86_64.so.1 \\
  --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \\
  --bind "$work" "$work" --dev /dev --proc /proc --chdir "$work" --die-with-parent \\
  "/ruix/store/${program#"$source_store"/store/}" "\$@"
EOF
  chmod +x "$work/bin/$(basename "$program")"
done
export PATH="$work/bin:$PATH"
ssh-keygen -q -t mldsa44-ed25519 -N '' -f "$work/clientkey"
deploy_pub=$("$ruix" substitute-key generate gate-deploy-1 --secret-out "$work/deploykey")
mkdir -p "$work/secrets/ruix-substitutes"
builder_pub=$("$ruix" substitute-key generate gate-builder-1 --secret-out "$work/secrets/ruix-substitutes/secret-key")
other_pub=$("$ruix" substitute-key generate gate-other-1 --secret-out "$work/otherkey")
echo "$builder_pub" > "$work/builder.pub"
echo "$other_pub" > "$work/other.pub"

cat > "$work/os.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/network-security.scm")
(import "channel:ruix/scheme/lib/ruix-self.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/network.scm")
(import "channel:ruix/scheme/lib/services/hardware.scm")
(import "channel:ruix/scheme/lib/services/ruix.scm")
(operating-system
  (host-name "builder")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions linux-server image-tools network-security ruix-self userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration "core-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         (service firewall-service-type (firewall-configuration (allow-tcp 22)))
         (service ruix-daemon-service-type)
         (service substitute-server-service-type
                  (substitute-server-configuration (substitute-port 8080) (substitute-interval 20)))
         (service kernel-module-lock-service-type))))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
"$ruix" image "$gen" --store "$store" --init "$init" --ruix "$machine_ruix" --output "$image" --size-mib 1024
echo "generation $gen"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
http_port=$((20000 + RANDOM % 20000))
qemu-system-x86_64 "${accel[@]}" -m 1024 \
  -netdev "user,id=net0,hostfwd=tcp::2222-:22,hostfwd=tcp::$http_port-:8080" -device e1000,netdev=net0 \
  -drive "file=$image,format=raw,if=ide,index=0" -boot c \
  -display none -serial "file:$work/serial.log" -monitor none -no-reboot &
pid=$!
for _ in $(seq 1 900); do vm true 2>/dev/null && break; sleep 1; done
vm true || { echo "no SSH" >&2; tail -n 30 "$work/serial.log" >&2; exit 1; }
echo "booted the build host"
bb=/bin/busybox
[[ $(vm "$bb cat /proc/sys/kernel/modules_disabled") == 1 ]] || { echo "module loading is not locked" >&2; exit 1; }
vm "/sbin/ruix ctl status" | grep -q '^ruix-daemon Running' || { vm "/sbin/ruix ctl status" >&2; exit 1; }
echo "build host: ruix-daemon runs; module loading is locked (kernel.modules_disabled = 1)"

"$ruix" deploy "$gen" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
  --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
  --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
  --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix --secrets "$work/secrets" \
  > "$work/deploy.txt" 2>&1 || { cat "$work/deploy.txt" >&2; exit 1; }
nft=$(basename "$(pick nftables-1.1.7)")
url=http://127.0.0.1:$http_port
for _ in $(seq 1 600); do
  curl -sf "$url/$nft.info" -o /dev/null && break
  sleep 2
done
curl -sf "$url/$nft.info" -o "$work/nft.info" || {
  echo "the build host does not serve $nft.info" >&2
  vm "$bb tail -n 20 /var/log/ruix/substitute-publish.log /var/log/ruix/substitute-http.log; /sbin/ruix ctl status" >&2
  exit 1
}
echo "substitute server: the build host serves signed substitutes of its store ($(vm "$bb ls /var/lib/ruix-substitutes | $bb grep -c '\.info$'") info documents)"

cat > "$work/nft.scm" <<'EOF'
(import "channel:ruix/scheme/lib/network-security.scm")
(module network-security (root "nftables-1.1.7" "out"))
EOF
"$ruix" build "$work/nft.scm" --store "$work/client" --substitute-urls "$url" \
  --trusted-keys "$work/builder.pub" > "$work/client.txt" 2> "$work/client.err" \
  || { cat "$work/client.err" >&2; exit 1; }
grep -q "built 0, substituted [1-9]" "$work/client.err" || { cat "$work/client.err" >&2; exit 1; }
[[ $(tail -n1 "$work/client.txt") == "/ruix/store/$nft" ]] || { cat "$work/client.txt" >&2; exit 1; }
echo "client: with the build host's key, nftables and its closure come from the build host: $(grep -o 'built 0, substituted [0-9]*' "$work/client.err")"

# Another key: no info document is accepted, so ruix builds instead
# (stopped here: it would build the whole chain).
timeout 90 "$ruix" build "$work/nft.scm" --store "$work/client-untrusted" --substitute-urls "$url" \
  --trusted-keys "$work/other.pub" > /dev/null 2> "$work/untrusted.err" || true
grep -q "no valid signature from a trusted key" "$work/untrusted.err" \
  || { echo "untrusted substitutes were not refused:" >&2; head -n 20 "$work/untrusted.err" >&2; exit 1; }
[[ ! -e "$work/client-untrusted/store/$nft" ]] || { echo "an untrusted substitute was accepted" >&2; exit 1; }
echo "client: with another key, the build host's substitutes are refused (no valid signature from a trusted key)"

vm "/sbin/ruix ctl poweroff" || true
for _ in $(seq 1 120); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
pid=
echo "Phase 25 substitute gate passed"

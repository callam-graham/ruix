#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 24 gate, network security: two QEMU machines (the server kernel),
# a and b, on a private LAN (192.168.77.0/24, a QEMU socket network), each
# with ruix's firewall, a WireGuard interface wg0 (10.77.0.0/24) to the
# other, declared in its operating-system, and Rosenpass for it
# (scheme/lib/services/network.scm). Each also reaches this host by QEMU's
# user network (eth0, SSH forwarded from 2222 and 2223).
# - The firewall's ruleset is loaded at boot (policy drop; SSH allowed on
#   eth0 and wg0 only): from b, a's SSH port cannot be reached over the
#   LAN (and a logs the drop) while ICMP passes; WireGuard's and
#   Rosenpass's UDP ports are open because their service type extends the
#   firewall.
# - The keys are secrets (`ruix deploy --secrets`). With b given a
#   Rosenpass key pair that a does not know, both WireGuard interfaces are
#   up but the exchange fails and each side keeps its own random
#   preshared key: no traffic passes the tunnel.
# - Once b has its Rosenpass keys, the two exchange a post-quantum key
#   (Classic McEliece and Kyber) and set it as WireGuard's preshared key on
#   both sides: the tunnel carries traffic, and a's SSH port answers b
#   through it. Rosenpass runs as its own account with only CAP_NET_ADMIN.
# - Two minutes later Rosenpass has replaced the key, again on both sides.
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, nftables-1.1.7,
#                      wireguard-tools-1.0.20260223 and rosenpass-0.2.3
#                      (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 and wg here
#   RUIX_QEMU_IMAGE    output image path (a's; b's is <path>.b); must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image_a=$RUIX_QEMU_IMAGE
image_b=$RUIX_QEMU_IMAGE.b
for i in "$image_a" "$image_b"; do [[ ! -e "$i" ]] || { echo "refusing to overwrite $i" >&2; exit 2; }; done
work=$(mktemp -d)
pid_a= pid_b=
cleanup() {
  for p in $pid_a $pid_b; do kill -TERM "$p" 2>/dev/null; wait "$p" 2>/dev/null; done || true
  [[ ${RUIX_KEEP_QEMU_WORK:-0} == 1 ]] && { echo "kept $work"; return; }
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

# ruix's OpenSSH 10.6 (post-quantum keys), wg and rosenpass, run from the
# source store.
pick() { ls -d "$source_store"/store/*-"$1"-out | head -n1; }
openssh=$(pick openssh-10.6p2)
musl=$(pick musl-1.2.6)
wgtools=$(pick wireguard-tools-1.0.20260223)
rosenpass=$(pick rosenpass-0.2.3)
mkdir -p "$work/bin"
for program in "$openssh/bin/ssh" "$openssh/bin/ssh-keygen" "$wgtools/bin/wg" "$rosenpass/bin/rosenpass"; do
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

# Keys: WireGuard's and Rosenpass's, for each machine, as secrets.
for m in a b; do
  mkdir -p "$work/secrets-$m/wireguard" "$work/secrets-$m/rosenpass-wg0"
  wg genkey > "$work/secrets-$m/wireguard/wg0.key"
  wg pubkey < "$work/secrets-$m/wireguard/wg0.key" > "$work/$m.wg.pub"
  rosenpass gen-keys --secret-key "$work/secrets-$m/rosenpass-wg0/secret-key" \
    --public-key "$work/secrets-$m/rosenpass-wg0/public-key"
  base64 -w0 "$work/secrets-$m/rosenpass-wg0/public-key" > "$work/$m.rosenpass.b64"
done
# b first with a Rosenpass key pair a does not know.
mkdir -p "$work/secrets-b-wrong/rosenpass-wg0"
cp -r "$work/secrets-b/wireguard" "$work/secrets-b-wrong/"
rosenpass gen-keys --secret-key "$work/secrets-b-wrong/rosenpass-wg0/secret-key" \
  --public-key "$work/secrets-b-wrong/rosenpass-wg0/public-key"
echo "keys: WireGuard a $(cat "$work/a.wg.pub"), b $(cat "$work/b.wg.pub");" \
  "Rosenpass public keys of $(stat -c %s "$work/secrets-a/rosenpass-wg0/public-key") bytes"

# The systems have no BusyBox; this one is a test tool (ping, wget,
# nslookup), linked by the "gate-tools" service below.
bb=/run/busybox-gate
system() {  # machine number peer peer-number
  cat > "$work/os-$1.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/network-security.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/network.scm")
(include-text peer-rosenpass-key "$3.rosenpass.b64")
(define bb (file-append "busybox-1.38.0" "/bin/busybox"))
(operating-system
  (host-name "$1")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools network-security userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (simple-service "lan" steelman-root-service-type
           (list (steelman-service "lan"
                   (list bb "sh" "-c" (string-append bb " ip link set eth1 up && " bb " ip address add 192.168.77.$2/24 dev eth1"))
                   (user "root") (capabilities "net_admin") (one-shot))))
         (service syslog-service-type)
         (simple-service "gate-tools" activation-service-type
           (list (activation-link bb "/run/busybox-gate")))
         (service openssh-service-type
                  (openssh-configuration "base-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         (service firewall-service-type
                  (firewall-configuration
                   (on-interface "eth0" (allow-tcp 22))
                   (on-interface "wg0" (allow-tcp 22))))
         (service wireguard-service-type
                  (wireguard-interface "wg0" (list "10.77.0.$2/24") 51820
                    (list (wireguard-peer "$3" "$(cat "$work/$3.wg.pub")" (list "10.77.0.$4/32")
                                          (peer-endpoint "192.168.77.$4:51820")
                                          (persistent-keepalive 5)
                                          (rosenpass-peer peer-rosenpass-key "192.168.77.$4:9999")))
                    (rosenpass-port 9999))))))
EOF
}
system a 1 b 2
system b 2 a 1
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen_a=$("$ruix" system build "$work/os-a.scm" --store "$store" | tail -n1)
gen_b=$("$ruix" system build "$work/os-b.scm" --store "$store" | tail -n1)
echo "generations: a $gen_a, b $gen_b"
"$ruix" image "$gen_a" --store "$store" --init "$init" --ruix "$machine_ruix" --output "$image_a" --size-mib 1024
"$ruix" image "$gen_b" --store "$store" --init "$init" --ruix "$machine_ruix" --output "$image_b" --size-mib 1024

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
port() { [[ $1 == a ]] && echo 2222 || echo 2223; }
on() {  # machine command
  local m=$1; shift
  ssh -p "$(port "$m")" -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"
}
lan_port=$((20000 + RANDOM % 20000))
boot() {  # machine image lan-netdev
  qemu-system-x86_64 "${accel[@]}" -m 768 \
    -netdev "user,id=net0,hostfwd=tcp::$(port "$1")-:22" -device e1000,netdev=net0 \
    -netdev "$3" -device "e1000,netdev=lan,mac=52:54:00:77:00:0$([[ $1 == a ]] && echo 1 || echo 2)" \
    -drive "file=$2,format=raw,if=ide,index=0" \
    -boot c -display none -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
}
boot a "$image_a" "socket,id=lan,listen=127.0.0.1:$lan_port"; pid_a=$!
sleep 2
boot b "$image_b" "socket,id=lan,connect=127.0.0.1:$lan_port"; pid_b=$!
for m in a b; do
  for _ in $(seq 1 900); do on "$m" true 2>/dev/null && break; sleep 1; done
  on "$m" true || { echo "$m: no SSH" >&2; tail -n 30 "$work/serial-$m.log" >&2; exit 1; }
done
echo "booted a and b"
deploy() {  # machine generation secrets
  "$ruix" deploy "$2" --target root@127.0.0.1 --port "$(port "$1")" --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix --secrets "$3" > "$work/deploy-$1.txt" 2>&1 || {
    cat "$work/deploy-$1.txt" >&2
    on "$1" "$bb tail -n 20 /var/log/ruix/wireguard-wg0.log /var/log/ruix/rosenpass-wg0.log" >&2 || true
    exit 1
  }
}
until_on() {  # machine seconds description command
  local m=$1 limit=$2 what=$3; shift 3
  for _ in $(seq 1 "$limit"); do on "$m" "$@" >/dev/null 2>&1 && return; sleep 1; done
  echo "timed out waiting for $what on $m" >&2
  on "$m" "$bb tail -n 20 /var/log/ruix/*.log; /sbin/ruix ctl status" >&2 || true
  exit 1
}
wg_on="/ruix/store/$(basename "$wgtools")/bin/wg"
# A TCP connection attempt from one machine: "open" (something answered),
# "refused" or "blocked" (no answer: dropped).
probe() {  # machine address port
  local out
  out=$(on "$1" "$bb wget -T 6 -O /dev/null http://$2:$3/ 2>&1" || true)
  case $out in
    *"timed out"*) echo blocked ;;
    *"refused"*) echo refused ;;
    *) echo open ;;
  esac
}

# The firewall.
ruleset=$(on a "/ruix/store/$(basename "$(pick nftables-1.1.7)")/sbin/nft list ruleset")
grep -q "policy drop" <<<"$ruleset" && grep -q 'iifname "eth0" tcp dport 22 accept' <<<"$ruleset" \
  && grep -q 'iifname "wg0" tcp dport 22 accept' <<<"$ruleset" && grep -q "udp dport 51820 accept" <<<"$ruleset" \
  && grep -q "udp dport 9999 accept" <<<"$ruleset" || { echo "a's ruleset: $ruleset" >&2; exit 1; }
on a "/ruix/store/$(basename "$(pick nftables-1.1.7)")/sbin/nft -c -f /etc/nftables-fallback.conf"
echo "firewall: a's ruleset is loaded (input policy drop; SSH on eth0 and wg0; WireGuard's and Rosenpass's UDP ports from their service type); the fallback ruleset is valid"
until_on b 120 "the LAN" "$bb ping -c 1 -W 2 192.168.77.1"
[[ $(probe b 192.168.77.1 22) == blocked ]] || { echo "a's SSH port answered b over the LAN" >&2; exit 1; }
until_on a 30 "the drop to be logged" "$bb dmesg | $bb grep 'ruix-firewall: .*SRC=192.168.77.2 .*DPT=22 '"
echo "firewall: b pings a over the LAN, but a's SSH port does not answer there (dropped and logged: $(on a "$bb dmesg | $bb grep -m1 -o 'ruix-firewall: IN=eth1 .*PROTO=TCP SPT=[0-9]* DPT=22'" | cut -c1-80)...)"

# WireGuard without the post-quantum key.
deploy a "$gen_a" "$work/secrets-a"
deploy b "$gen_b" "$work/secrets-b-wrong"
until_on a 120 "wg0" "$wg_on show wg0 peers | $bb grep -q ."
until_on b 120 "wg0" "$wg_on show wg0 peers | $bb grep -q ."
on b "/sbin/ruix ctl status" | grep -q '^rosenpass-wg0 Running' \
  || { echo "b's Rosenpass is not running" >&2; on b "/sbin/ruix ctl status" >&2; exit 1; }
sleep 30
if on a "$bb ping -c 3 -W 2 10.77.0.2" >/dev/null 2>&1; then echo "the tunnel passed traffic without Rosenpass's key" >&2; exit 1; fi
psk_a=$(on a "$wg_on show wg0 preshared-keys" | cut -f2)
psk_b=$(on b "$wg_on show wg0 preshared-keys" | cut -f2)
[[ $psk_a != "(none)" && $psk_b != "(none)" && $psk_a != "$psk_b" ]] || { echo "preshared keys: a $psk_a b $psk_b" >&2; exit 1; }
echo "WireGuard: wg0 is up on both, but b's Rosenpass key is not the one a knows: no key is exchanged, each side keeps its own random preshared key, and no traffic passes"

# Rosenpass, with b's own keys.
deploy b "$gen_b" "$work/secrets-b"
# A running service keeps the secrets it read: Rosenpass restarts to load them.
on b "/sbin/ruix ctl restart rosenpass-wg0" || { on b "/sbin/ruix ctl status; $bb tail -n 20 /var/log/ruix/rosenpass-wg0.log" >&2; exit 1; }
until_on b 300 "the tunnel" "$bb ping -c 1 -W 2 10.77.0.1"
psk_a=$(on a "$wg_on show wg0 preshared-keys" | cut -f2)
psk_b=$(on b "$wg_on show wg0 preshared-keys" | cut -f2)
[[ $psk_a == "$psk_b" ]] || { echo "preshared keys differ: a $psk_a b $psk_b" >&2; exit 1; }
[[ $(probe b 10.77.0.1 22) == open ]] || { echo "a's SSH port does not answer b through the tunnel" >&2; exit 1; }
rp=$(on a 'for p in /proc/[0-9]*; do
    /run/busybox-gate tr "\0" " " < $p/cmdline 2>/dev/null | /run/busybox-gate grep -q "^/ruix/store/[^ ]*/bin/rosenpass exchange-config" && /run/busybox-gate grep -E "^(Uid|CapEff):" $p/status
  done; true')
grep -q "Uid:[[:space:]]*124[[:space:]]" <<<"$rp" && grep -q "CapEff:[[:space:]]*0000000000001000" <<<"$rp" \
  || { echo "rosenpass: $rp" >&2; exit 1; }
echo "Rosenpass: a and b exchanged a post-quantum key, now WireGuard's preshared key on both sides; b pings a through wg0 and a's SSH port answers there; rosenpass runs as uid 124 with only CAP_NET_ADMIN"
first=$psk_a
until_on a 300 "Rosenpass to replace the key" "[ \"\$($wg_on show wg0 preshared-keys | $bb cut -f2)\" != '$first' ]"
until_on b 60 "the same key on b" "[ \"\$($wg_on show wg0 preshared-keys | $bb cut -f2)\" = \"$(on a "$wg_on show wg0 preshared-keys" | cut -f2)\" ]"
until_on b 60 "the tunnel after the new key" "$bb ping -c 1 -W 2 10.77.0.1"
echo "Rosenpass: the preshared key was replaced on both sides, and the tunnel still carries traffic"

for m in a b; do on "$m" "/sbin/ruix ctl poweroff" || true; done
for p in $pid_a $pid_b; do for _ in $(seq 1 120); do kill -0 "$p" 2>/dev/null || break; sleep 1; done; done
pid_a= pid_b=
echo "Phase 24 network gate passed"

#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 25b gate, dynamic DNS and moving endpoints: two QEMU machines on
# the server kernel, on a WAN (192.168.2.0/24, a QEMU socket network).
# - isp stands in for the ISP and its DNS: it hands out addresses by DHCP
#   (dnsmasq, reserving 192.168.2.10 for the router), answers DNS for
#   gate.test from a hosts directory, and runs a stand-in dyndns2 server
#   (port 8053, BusyBox inetd) that writes the name's address there. It is
#   also a machine away from home: its WireGuard peer is the router, named
#   vpn.gate.test, with Rosenpass at the same name.
# - router keeps vpn.gate.test at its WAN address (dynamic-dns-service-type,
#   `ruix ddns`), answers that name with its LAN address itself
#   (split-horizon, unbound-local-address), and knows isp's peer without an
#   endpoint (it roams).
# The checks: the record follows the router's address; isp's WireGuard
# and Rosenpass find the router by name and the tunnel works; the router's
# address changes (192.168.2.20), the record follows, isp's watcher
# (`ruix wireguard watch`) moves the WireGuard endpoint and restarts
# Rosenpass, and the tunnel works again with a fresh post-quantum key,
# with nothing done on isp's WireGuard. During the move isp accepts only
# replies from the router's new address, as a machine behind NAT does.
# Each machine also has QEMU's user network (mgmt, SSH forwarded from
# 2222 and 2223).
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, nftables-1.1.7,
#                      wireguard-tools-1.0.20260223, rosenpass-0.2.3,
#                      dnsmasq-2.93 and unbound-1.26.3 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6, wg and
#                      rosenpass here
#   RUIX_QEMU_IMAGE    output image path prefix (<path>.isp, .router); none
#                      may exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
machines=(isp router)
for m in "${machines[@]}"; do
  [[ ! -e "$RUIX_QEMU_IMAGE.$m" ]] || { echo "refusing to overwrite $RUIX_QEMU_IMAGE.$m" >&2; exit 2; }
done
work=$(mktemp -d)
pids=()
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null; wait "$p" 2>/dev/null; done || true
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

# Keys: WireGuard's and Rosenpass's for each machine, and the router's
# dynamic DNS token.
for m in "${machines[@]}"; do
  mkdir -p "$work/secrets-$m/wireguard" "$work/secrets-$m/rosenpass-wg0"
  wg genkey > "$work/secrets-$m/wireguard/wg0.key"
  wg pubkey < "$work/secrets-$m/wireguard/wg0.key" > "$work/$m.wg.pub"
  rosenpass gen-keys --secret-key "$work/secrets-$m/rosenpass-wg0/secret-key" \
    --public-key "$work/secrets-$m/rosenpass-wg0/public-key"
  base64 -w0 "$work/secrets-$m/rosenpass-wg0/public-key" > "$work/$m.rosenpass.b64"
done
mkdir -p "$work/secrets-router/dynamic-dns"
echo gate-token-1 > "$work/secrets-router/dynamic-dns/token"
expected_auth=$(printf 'vpn.gate.test:gate-token-1' | base64 -w0)

# The stand-in dyndns2 server: BusyBox inetd runs this for each
# connection, checks the token, and writes the name's address where isp's
# dnsmasq reads hosts.
cat > "$work/ddns-update.sh" <<EOF
#!/bin/busybox sh
bb=/bin/busybox
cr=\$(printf '\r')
IFS= read -r request
auth=
while IFS= read -r line; do
  line=\${line%\$cr}
  [ -z "\$line" ] && break
  case "\$line" in
    [Aa]uthorization:\ Basic\ $expected_auth) auth=yes ;;
  esac
done
host=\$(echo "\$request" | \$bb sed -n 's/.*[?&]hostname=\([^& ]*\).*/\1/p')
ip=\$(echo "\$request" | \$bb sed -n 's/.*[?&]myip=\([0-9.]*\).*/\1/p')
if [ -z "\$auth" ]; then
  body=badauth
elif [ "\$host" != vpn.gate.test ] || [ -z "\$ip" ]; then
  body=nohost
else
  echo "\$ip vpn.gate.test" > /var/lib/ddns-tmp/vpn
  \$bb mv /var/lib/ddns-tmp/vpn /var/lib/ddns-hosts/vpn
  body="good \$ip"
fi
echo "\$host \$ip \$body" >> /var/lib/ddns-tmp/log
printf 'HTTP/1.1 200 OK\r\nContent-Length: %s\r\nConnection: close\r\n\r\n%s' "\${#body}" "\$body"
EOF
printf '8053 stream tcp nowait root /bin/busybox sh /etc/ddns-update\n' > "$work/ddns-inetd.conf"

mac() { echo "52:54:00:25:1$1:0$2"; }  # machine number, interface number
system() {  # name peer services...
  local name=$1 peer=$2; shift 2
  cat > "$work/os-$name.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/network-security.scm")
(import "channel:ruix/scheme/lib/network-services.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/network.scm")
(import "channel:ruix/scheme/lib/services/router.scm")
(include-text peer-rosenpass-key "$peer.rosenpass.b64")
(include-text ddns-update "ddns-update.sh")
(include-text ddns-inetd "ddns-inetd.conf")
(operating-system
  (host-name "$name")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions linux-server image-tools network-security network-services userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (list (service syslog-service-type)
         (service openssh-service-type
                  (openssh-configuration "core-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         $*)))
EOF
}

system isp router "
         (service networking-service-type
                  (networking-configuration
                   (network-interface \"mgmt\" (interface-mac \"$(mac 1 0)\") (interface-addresses \"10.0.2.15/24\"))
                   (network-interface \"wan\" (interface-mac \"$(mac 1 1)\") (interface-addresses \"192.168.2.1/24\"))
                   (name-servers \"192.168.2.1\")))
         (service dnsmasq-service-type
                  (dnsmasq-configuration
                   (dnsmasq-interfaces \"wan\")
                   (dhcp-range \"192.168.2.100\" \"192.168.2.150\" \"1h\")
                   (dhcp-host \"$(mac 2 1)\" \"192.168.2.10\" \"router\")
                   (dnsmasq-option \"hostsdir=/var/lib/ddns-hosts\")
                   ;; Answer gate.test itself (no upstream): musl's resolver
                   ;; fails a name whose AAAA query fails.
                   (dnsmasq-option \"local=/gate.test/\")))
         (simple-service \"ddns-dirs\" activation-service-type
           (list (create-directory \"/var/lib/ddns-hosts\" 493) (create-directory \"/var/lib/ddns-tmp\" 493)))
         (simple-service \"ddns-files\" etc-service-type
           (list (etc-file \"/etc/ddns-update\" ddns-update 493) (etc-file \"/etc/ddns-inetd.conf\" ddns-inetd)))
         (simple-service \"ddns-server\" steelman-root-service-type
           (list (steelman-service \"ddns-server\"
                   (list \"/bin/busybox\" \"inetd\" \"-f\" \"-e\" \"/etc/ddns-inetd.conf\")
                   (user \"root\") (no-sandbox) (requirement \"networking\"))))
         (service firewall-service-type
                  (firewall-configuration
                   (on-interface \"mgmt\" (allow-tcp 22))
                   (on-interface \"wan\" (allow-tcp 8053))))
         (service wireguard-service-type
                  (wireguard-interface \"wg0\" (list \"10.8.0.2/32\") 51820
                    (list (wireguard-peer \"router\" \"$(cat "$work/router.wg.pub")\" (list \"10.8.0.0/24\")
                                          (peer-endpoint \"vpn.gate.test:51820\")
                                          (persistent-keepalive 5)
                                          (rosenpass-peer peer-rosenpass-key \"vpn.gate.test:9999\")))
                    (rosenpass-port 9999)
                    (endpoint-refresh-interval 5)))"

system router isp "
         (service networking-service-type
                  (networking-configuration
                   (network-interface \"mgmt\" (interface-mac \"$(mac 2 0)\") (interface-addresses \"10.0.2.15/24\"))
                   (network-interface \"wan\" (interface-mac \"$(mac 2 1)\") (interface-dhcp))
                   (name-servers \"127.0.0.1\")))
         (service unbound-service-type
                  (unbound-configuration
                   (unbound-listen \"127.0.0.1\")
                   (unbound-local-address \"vpn.gate.test\" \"192.168.10.1\")))
         (service dynamic-dns-service-type
                  (dynamic-dns-configuration
                   (ddns-hostname \"vpn.gate.test\")
                   (ddns-dyndns2 \"http://192.168.2.1:8053\")
                   (ddns-interface \"wan\")
                   (ddns-accept-private)
                   (ddns-insecure-http)
                   (ddns-interval 5)))
         (service firewall-service-type
                  (firewall-configuration (on-interface \"mgmt\" (allow-tcp 22))))
         (service wireguard-service-type
                  (wireguard-interface \"wg0\" (list \"10.8.0.1/24\") 51820
                    (list (wireguard-peer \"isp\" \"$(cat "$work/isp.wg.pub")\" (list \"10.8.0.2/32\")
                                          (rosenpass-peer peer-rosenpass-key)))
                    (rosenpass-port 9999)))"

export RUIX_CHANNEL_PATH="ruix=$PWD"
declare -A gen
for m in "${machines[@]}"; do
  gen[$m]=$("$ruix" system build "$work/os-$m.scm" --store "$store" | tail -n1)
  "$ruix" image "${gen[$m]}" --store "$store" --init "$init" --ruix "$machine_ruix" \
    --output "$RUIX_QEMU_IMAGE.$m" --size-mib 1024
done
echo "generations: isp ${gen[isp]}, router ${gen[router]}"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
port() { case $1 in isp) echo 2222 ;; router) echo 2223 ;; esac; }
num() { case $1 in isp) echo 1 ;; router) echo 2 ;; esac; }
on() {  # machine command
  local m=$1; shift
  ssh -p "$(port "$m")" -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"
}
wan_port=$((20000 + RANDOM % 20000))
boot() {  # machine wan-netdev
  local n; n=$(num "$1")
  qemu-system-x86_64 "${accel[@]}" -m 768 \
    -netdev "user,id=mgmt,hostfwd=tcp::$(port "$1")-:22" -device "e1000,netdev=mgmt,mac=$(mac "$n" 0)" \
    -netdev "$2" -device "e1000,netdev=wan,mac=$(mac "$n" 1)" \
    -drive "file=$RUIX_QEMU_IMAGE.$1,format=raw,if=ide,index=0" \
    -boot c -display none -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
  pids+=($!)
}
boot isp "socket,id=wan,listen=127.0.0.1:$wan_port"
sleep 2
boot router "socket,id=wan,connect=127.0.0.1:$wan_port"
for m in "${machines[@]}"; do
  for _ in $(seq 1 900); do on "$m" true 2>/dev/null && break; sleep 1; done
  on "$m" true || { echo "$m: no SSH" >&2; tail -n 30 "$work/serial-$m.log" >&2; exit 1; }
done
echo "booted isp and router"
bb=/bin/busybox
diagnose() {
  for m in "${machines[@]}"; do
    echo "--- $m" >&2
    on "$m" "/sbin/ruix ctl status; $bb tail -n 15 /var/log/ruix/*.log; $bb cat /var/lib/ddns-tmp/log 2>/dev/null" >&2 || true
  done
}
until_on() {  # machine seconds description command
  local m=$1 limit=$2 what=$3; shift 3
  for _ in $(seq 1 "$limit"); do on "$m" "$@" >/dev/null 2>&1 && return; sleep 1; done
  echo "timed out waiting for $what on $m" >&2
  diagnose
  exit 1
}
deploy() {  # machine
  "$ruix" deploy "${gen[$1]}" --target root@127.0.0.1 --port "$(port "$1")" --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix --secrets "$work/secrets-$1" \
    > "$work/deploy-$1.txt" 2>&1 || { cat "$work/deploy-$1.txt" >&2; diagnose; exit 1; }
}
wg_on="/ruix/store/$(basename "$wgtools")/bin/wg"
resolve_on_isp() { on isp "$bb nslookup vpn.gate.test 192.168.2.1 2>/dev/null" | sed -n 's/^Address: \(192\.[0-9.]*\)$/\1/p' | tail -n1; }
psk() { on "$1" "$wg_on show wg0 preshared-keys" | cut -f2; }

deploy isp
deploy router

# Dynamic DNS: the record follows the router's WAN address.
until_on isp 120 "the router's first update" "$bb grep -q 'vpn.gate.test 192.168.2.10 good' /var/lib/ddns-tmp/log"
[[ $(resolve_on_isp) == 192.168.2.10 ]] || { echo "vpn.gate.test: $(resolve_on_isp)" >&2; diagnose; exit 1; }
on isp "$bb grep -q 'badauth' /var/lib/ddns-tmp/log" && { echo "an update was refused" >&2; diagnose; exit 1; }
echo "dynamic DNS: the router published vpn.gate.test at its WAN address 192.168.2.10 (dyndns2, with its token)"
split=$(on router "$bb nslookup vpn.gate.test 127.0.0.1" | sed -n 's/^Address: \(192\.[0-9.]*\)$/\1/p' | tail -n1)
[[ $split == 192.168.10.1 ]] || { echo "the router's Unbound answers vpn.gate.test with '$split'" >&2; diagnose; exit 1; }
echo "split-horizon DNS: the router's Unbound answers vpn.gate.test with its LAN address 192.168.10.1"

# The tunnel, to a peer found by name.
until_on isp 420 "the tunnel" "$bb ping -c 1 -W 2 10.8.0.1"
first=$(psk isp)
[[ $first != "(none)" && $first == "$(psk router)" ]] || { echo "preshared keys: isp $first router $(psk router)" >&2; diagnose; exit 1; }
on isp "$bb grep -q 'endpoint vpn.gate.test:51820 is now 192.168.2.10:51820' /var/log/ruix/wireguard-wg0-endpoints.log" \
  || { echo "isp's watcher did not set the endpoint" >&2; diagnose; exit 1; }
echo "WireGuard: isp found the router as vpn.gate.test (endpoint 192.168.2.10:51820, set by its watcher); Rosenpass exchanged a key; isp pings 10.8.0.1"

# The router's address changes. isp behaves as if behind NAT, as a
# machine away from home is: nothing new from the router's new address
# gets in over UDP, only replies (its dyndns2 server, TCP, still
# answers the router). Otherwise the router's own handshake from there
# would move isp's endpoint (WireGuard follows authenticated peers), and
# the watcher would have nothing to do.
nft_on="/ruix/store/$(basename "$(pick nftables-1.1.7)")/sbin/nft"
on isp "$nft_on insert rule inet ruix-firewall input ip saddr 192.168.2.20 meta l4proto udp ct state new drop"
on router "/sbin/ruix ctl stop dhcp-wan; $bb ip address flush dev wan; $bb ip address add 192.168.2.20/24 dev wan"
echo "the router's WAN address is now 192.168.2.20"
until_on isp 120 "the router's second update" "$bb grep -q 'vpn.gate.test 192.168.2.20 good' /var/lib/ddns-tmp/log"
[[ $(resolve_on_isp) == 192.168.2.20 ]] || { echo "vpn.gate.test: $(resolve_on_isp)" >&2; diagnose; exit 1; }
echo "dynamic DNS: vpn.gate.test followed it to 192.168.2.20"
until_on isp 120 "Rosenpass to restart" "$bb grep -q 'restarted rosenpass-wg0 (its peer moved' /var/log/ruix/wireguard-wg0-endpoints.log"
until_on isp 600 "the endpoint to move" "$bb grep -q 'endpoint vpn.gate.test:51820 is now 192.168.2.20:51820' /var/log/ruix/wireguard-wg0-endpoints.log"
until_on isp 600 "the tunnel after the move" "$bb ping -c 1 -W 2 10.8.0.1"
until_on isp 300 "a new key on both sides" "[ \"\$($wg_on show wg0 preshared-keys | $bb cut -f2)\" != '$first' ]"
until_on router 120 "the same key on the router" "[ \"\$($wg_on show wg0 preshared-keys | $bb cut -f2)\" = \"$(psk isp)\" ]"
endpoint=$(on isp "$wg_on show wg0 endpoints" | cut -f2)
[[ $endpoint == 192.168.2.20:51820 ]] || { echo "isp's endpoint: $endpoint" >&2; diagnose; exit 1; }
echo "moving endpoint: isp's watcher restarted Rosenpass and moved WireGuard's endpoint to 192.168.2.20:51820; a fresh post-quantum key was exchanged and isp pings 10.8.0.1 again, with nothing changed on isp"

for m in "${machines[@]}"; do on "$m" "/sbin/ruix ctl poweroff" || true; done
for p in "${pids[@]}"; do
  for _ in $(seq 1 120); do kill -0 "$p" 2>/dev/null || break; sleep 1; done
done
pids=()
echo "Phase 25b gate passed"

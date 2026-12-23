#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 25 gate, a home router: three QEMU machines on the server kernel.
# - isp stands in for the ISP's router: on the WAN (192.168.2.0/24, a QEMU
#   socket network) it hands out addresses by DHCP (dnsmasq without DNS),
#   reserving 192.168.2.10 for the router. It is also a road-warrior
#   device outside the home, joining the router over WireGuard.
# - router (scheme/lib/services/base.scm, network.scm, router.scm): its
#   interfaces are named by MAC address (mgmt, wan, lan) and VLAN 20 on
#   lan is iot; wan takes its address from isp by DHCP; it forwards, with
#   NAT to the WAN and a port forward (WAN port 8080 to lan-host's port
#   80); dnsmasq serves DHCP and DNS on lan and iot (lan-host reserved as
#   "nas"), with Unbound as its upstream; WireGuard on wg0, whose one peer
#   (isp) has a static post-quantum preshared key made by `ruix wireguard
#   peer`.
# - lan-host is a machine on the LAN (a second QEMU socket network): its
#   address comes from the router by DHCP, and it has an address on the
#   iot VLAN.
# The checks: the DHCP leases on both sides, and a renewal; DNS for the LAN's names
# (dnsmasq) and through Unbound; NAT (isp has no route back to the LAN,
# yet lan-host reaches it); the port forward; a WAN connection to the LAN
# (isp given a route to it) dropped by the forward chain and logged; WireGuard refused with a wrong
# preshared key and working with the right one, reaching the LAN through
# the tunnel.
# Each machine also has QEMU's user network (mgmt, SSH forwarded from
# 2222, 2223 and 2224).
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, nftables-1.1.7,
#                      wireguard-tools-1.0.20260223, dnsmasq-2.93 and
#                      unbound-1.26.3 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 here
#   RUIX_QEMU_IMAGE    output image path prefix (<path>.isp, .router,
#                      .lan); none may exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
machines=(isp router lan)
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

# ruix's OpenSSH 10.6 (post-quantum keys), run from the source store.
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

# WireGuard: the router's key, and isp as a device made by `ruix wireguard
# peer` (its configuration file gives isp's own secrets).
router_pub=$("$ruix" wireguard keypair --secrets "$work/secrets-router" --interface wg0)
isp_peer=$("$ruix" wireguard peer isp --secrets "$work/secrets-router" --interface wg0 \
  --address 10.8.0.2/32 --endpoint 192.168.2.10:51820 --allowed-ips 10.8.0.0/24,192.168.10.0/24 \
  --keepalive 5 --out "$work" 2>/dev/null)
conf_value() { sed -n "s/^$1 = //p" "$work/isp.conf"; }
mkdir -p "$work/secrets-isp/wireguard/wg0" "$work/secrets-isp-wrong/wireguard/wg0"
conf_value PrivateKey > "$work/secrets-isp/wireguard/wg0.key"
conf_value PresharedKey > "$work/secrets-isp/wireguard/wg0/router.psk"
cp "$work/secrets-isp/wireguard/wg0.key" "$work/secrets-isp-wrong/wireguard/"
head -c 32 /dev/urandom | base64 > "$work/secrets-isp-wrong/wireguard/wg0/router.psk"
[[ $(conf_value PublicKey) == "$router_pub" ]] || { echo "isp.conf names another server key" >&2; exit 1; }
echo "keys: the router's WireGuard key $router_pub; ruix wireguard peer declared: $isp_peer"

mac() { echo "52:54:00:25:0$1:0$2"; }  # machine number, interface number
mkdir -p "$work/www"
system() {  # name services...
  local name=$1; shift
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
(define bb (file-append "busybox-1.38.0" "/bin/busybox"))
;; A web server answering with the machine's name.
(define (web name)
  (simple-service "web" steelman-root-service-type
    (list (steelman-service "web"
            (list bb "sh" "-c" (string-append bb " mkdir -p /run/www && echo " name " > /run/www/index.html && exec /sbin/ruix serve /run/www --listen 0.0.0.0:80"))
            (user "root") (capabilities "net_bind_service") (writable-paths "/run")
            (requirement "networking")))))
(operating-system
  (host-name "$name")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools network-security network-services userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (list (service syslog-service-type)
         (simple-service "gate-tools" activation-service-type
           (list (activation-link bb "/run/busybox-gate")))
         (service openssh-service-type
                  (openssh-configuration "base-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         $*)))
EOF
}

system isp "
         (service networking-service-type
                  (networking-configuration
                   (network-interface \"mgmt\" (interface-mac \"$(mac 1 0)\") (interface-addresses \"10.0.2.15/24\"))
                   (network-interface \"wan\" (interface-mac \"$(mac 1 1)\") (interface-addresses \"192.168.2.1/24\"))
                   ;; A static route (checked; nothing is sent there). isp has no
                   ;; route to the LAN, so only masquerading lets the LAN reach it.
                   (network-route \"192.168.99.0/24\" \"192.168.2.10\")))
         (service dnsmasq-service-type
                  (dnsmasq-configuration
                   (dnsmasq-interfaces \"wan\")
                   (dhcp-range \"192.168.2.100\" \"192.168.2.150\" \"2m\")
                   (dhcp-host \"$(mac 2 1)\" \"192.168.2.10\" \"router\")
                   (dnsmasq-without-dns)))
         (web \"isp\")
         (service firewall-service-type
                  (firewall-configuration
                   (on-interface \"mgmt\" (allow-tcp 22))
                   (on-interface \"wan\" (allow-tcp 80))))
         (service wireguard-service-type
                  (wireguard-interface \"wg0\" (list \"10.8.0.2/32\") 51820
                    (list (wireguard-peer \"router\" \"$router_pub\" (list \"10.8.0.0/24\" \"192.168.10.0/24\")
                                          (peer-endpoint \"192.168.2.10:51820\")
                                          (persistent-keepalive 5)
                                          (preshared-key)))))"

system router "
         (service networking-service-type
                  (networking-configuration
                   (network-interface \"mgmt\" (interface-mac \"$(mac 2 0)\") (interface-addresses \"10.0.2.15/24\"))
                   (network-interface \"wan\" (interface-mac \"$(mac 2 1)\") (interface-dhcp))
                   (network-interface \"lan\" (interface-mac \"$(mac 2 2)\") (interface-addresses \"192.168.10.1/24\"))
                   (network-vlan \"iot\" \"lan\" 20 (interface-addresses \"192.168.20.1/24\"))
                   (name-servers \"127.0.0.1\")
                   (ip-forwarding)))
         (service unbound-service-type
                  (unbound-configuration
                   (unbound-listen \"127.0.0.1\" \"127.0.0.1@5335\")
                   ;; No internet here: a local name stands in for recursion.
                   (unbound-option \"local-data: \\\"gate.test. A 192.0.2.7\\\"\")))
         (service dnsmasq-service-type
                  (dnsmasq-configuration
                   (dnsmasq-interfaces \"lan\" \"iot\")
                   (dhcp-range \"192.168.10.100\" \"192.168.10.200\" \"1h\")
                   (dhcp-range \"192.168.20.100\" \"192.168.20.200\" \"1h\")
                   (dhcp-host \"$(mac 3 1)\" \"192.168.10.5\" \"nas\")
                   (local-domain \"home.arpa\")
                   (dns-upstream \"127.0.0.1#5335\")))
         (service firewall-service-type
                  (firewall-configuration
                   (on-interface \"mgmt\" (allow-tcp 22))
                   (forward (on-interface \"lan\" (allow-all))
                            (on-interface \"wg0\" (allow-all))
                            (on-interface \"iot\" (to-interface \"wan\" (allow-all))))
                   (masquerade \"wan\")
                   (port-forward \"wan\" \"tcp\" 8080 \"192.168.10.5\" 80)))
         (service wireguard-service-type
                  (wireguard-interface \"wg0\" (list \"10.8.0.1/24\") 51820
                    (list $isp_peer)))"

system lan "
         (service networking-service-type
                  (networking-configuration
                   (network-interface \"mgmt\" (interface-mac \"$(mac 3 0)\") (interface-addresses \"10.0.2.15/24\"))
                   (network-interface \"lan\" (interface-mac \"$(mac 3 1)\") (interface-dhcp))
                   (network-vlan \"iot\" \"lan\" 20 (interface-addresses \"192.168.20.50/24\"))))
         (web \"lan-host\")
         (service firewall-service-type
                  (firewall-configuration
                   (on-interface \"mgmt\" (allow-tcp 22))
                   (on-interface \"lan\" (allow-tcp 80))))"

export RUIX_CHANNEL_PATH="ruix=$PWD"
declare -A gen
for m in "${machines[@]}"; do
  gen[$m]=$("$ruix" system build "$work/os-$m.scm" --store "$store" | tail -n1)
  "$ruix" image "${gen[$m]}" --store "$store" --init "$init" --ruix "$machine_ruix" \
    --output "$RUIX_QEMU_IMAGE.$m" --size-mib 1024
done
echo "generations: isp ${gen[isp]}, router ${gen[router]}, lan ${gen[lan]}"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
port() { case $1 in isp) echo 2222 ;; router) echo 2223 ;; lan) echo 2224 ;; esac; }
on() {  # machine command
  local m=$1; shift
  ssh -p "$(port "$m")" -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"
}
wan_port=$((20000 + RANDOM % 10000))
lan_port=$((30000 + RANDOM % 10000))
boot() {  # machine number image lan-netdev-args...
  local m=$1 n=$2 image=$3; shift 3
  qemu-system-x86_64 "${accel[@]}" -m 640 \
    -netdev "user,id=net0,hostfwd=tcp::$(port "$m")-:22" -device "e1000,netdev=net0,mac=$(mac "$n" 0)" \
    "$@" \
    -drive "file=$image,format=raw,if=ide,index=0" \
    -boot c -display none -serial "file:$work/serial-$m.log" -monitor none -no-reboot &
  pids+=($!)
}
boot isp 1 "$RUIX_QEMU_IMAGE.isp" \
  -netdev "socket,id=wan,listen=127.0.0.1:$wan_port" -device "e1000,netdev=wan,mac=$(mac 1 1)"
sleep 2
# The router listens for the LAN and connects to isp's WAN; it names its
# interfaces by MAC address, whatever order QEMU gives them.
boot router 2 "$RUIX_QEMU_IMAGE.router" \
  -netdev "socket,id=lan,listen=127.0.0.1:$lan_port" -device "e1000,netdev=lan,mac=$(mac 2 2)" \
  -netdev "socket,id=wan,connect=127.0.0.1:$wan_port" -device "e1000,netdev=wan,mac=$(mac 2 1)"
sleep 2
boot lan 3 "$RUIX_QEMU_IMAGE.lan" \
  -netdev "socket,id=lan,connect=127.0.0.1:$lan_port" -device "e1000,netdev=lan,mac=$(mac 3 1)"
for m in "${machines[@]}"; do
  for _ in $(seq 1 900); do on "$m" true 2>/dev/null && break; sleep 1; done
  on "$m" true || { echo "$m: no SSH" >&2; tail -n 30 "$work/serial-$m.log" >&2; exit 1; }
done
echo "booted isp, router and lan-host"

# The systems have no BusyBox; this one is a test tool (ping, wget,
# nslookup), linked by the "gate-tools" service below.
bb=/run/busybox-gate
deploy() {  # machine secrets
  "$ruix" deploy "${gen[$1]}" --target root@127.0.0.1 --port "$(port "$1")" --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix --secrets "$2" > "$work/deploy-$1.txt" 2>&1 || {
    cat "$work/deploy-$1.txt" >&2
    on "$1" "$bb tail -n 20 /var/log/ruix/wireguard-wg0.log" >&2 || true
    exit 1
  }
}
until_on() {  # machine seconds description command
  local m=$1 limit=$2 what=$3; shift 3
  for _ in $(seq 1 "$limit"); do on "$m" "$@" >/dev/null 2>&1 && return; sleep 1; done
  echo "timed out waiting for $what on $m" >&2
  on "$m" "$bb tail -n 20 /var/log/ruix/*.log; /sbin/ruix ctl status; $bb ip address" >&2 || true
  exit 1
}
fetch() {  # machine url: the page, or nothing
  on "$1" "$bb wget -T 6 -q -O - $2 2>/dev/null" || true
}
wg_on="/ruix/store/$(basename "$(pick wireguard-tools-1.0.20260223)")/bin/wg"
nft_on="/ruix/store/$(basename "$(pick nftables-1.1.7)")/sbin/nft"

# Interfaces and DHCP.
links=$(on router "$bb ip -o link")
for n in mgmt wan lan iot@lan; do grep -q " $n:" <<<"$links" || { echo "router links: $links" >&2; exit 1; }; done
until_on router 120 "wan's lease from isp" "$bb ip -4 address show wan | $bb grep -q 'inet 192.168.2.10/'"
until_on lan 120 "lan-host's lease from the router" "$bb ip -4 address show lan | $bb grep -q 'inet 192.168.10.5/'"
on lan "$bb ip route" | grep -q "default via 192.168.10.1 dev lan" \
  || { echo "lan-host's routes: $(on lan "$bb ip route")" >&2; exit 1; }
echo "networking: the router's interfaces are named by MAC address (mgmt, wan, lan) with VLAN iot on lan; wan has 192.168.2.10 from isp's DHCP, lan-host 192.168.10.5 from the router's (reserved as nas), with the router as its gateway"

lease_end() { on isp "$bb awk '\$3 == \"192.168.2.10\" { print \$1 }' /var/lib/dnsmasq/leases"; }
first_end=$(lease_end); leased_at=$SECONDS

# DNS: the LAN's names from dnsmasq, others through Unbound.
until_on lan 60 "DNS" "$bb nslookup nas.home.arpa 192.168.10.1 | $bb grep -q 192.168.10.5"
on lan "$bb nslookup gate.test 192.168.10.1" | grep -q 192.0.2.7 \
  || { echo "gate.test: $(on lan "$bb nslookup gate.test 192.168.10.1" 2>&1)" >&2; exit 1; }
on lan "$bb ping -c 1 -W 2 192.168.20.1" >/dev/null && on lan "$bb nslookup nas.home.arpa 192.168.20.1" | grep -q 192.168.10.5 \
  || { echo "the router does not answer on the iot VLAN" >&2; exit 1; }
echo "DNS: lan-host resolves nas.home.arpa (dnsmasq, from its reservation) and gate.test (through Unbound) at the router, on lan and on the iot VLAN"

# What the machines show when a check fails.
diagnose() {
  for m in "$@"; do
    echo "--- $m" >&2
    on "$m" "$bb ip address; $bb ip route; $bb cat /proc/sys/net/ipv4/ip_forward; $nft_on list ruleset; $bb dmesg | $bb tail -n 15; /sbin/ruix ctl status; $bb tail -n 5 /var/log/ruix/*.log" >&2 || true
  done
}

# NAT and the port forward.
[[ $(fetch lan http://192.168.2.1/) == isp ]] || {
  echo "lan-host cannot reach isp: $(on lan "$bb wget -T 6 -O - http://192.168.2.1/ 2>&1")" >&2
  diagnose router isp lan; exit 1
}
until_on isp 30 "the port forward" "[ \"\$($bb wget -T 6 -q -O - http://192.168.2.10:8080/)\" = lan-host ]"
echo "NAT: lan-host fetches isp's page through the router, though isp has no route to the LAN (masquerading); isp fetches lan-host's page from the router's WAN port 8080 (the port forward)"
on isp "$bb ip route" | grep -q "^192.168.99.0/24 via 192.168.2.10 dev wan" \
  || { echo "isp's static route is missing: $(on isp "$bb ip route")" >&2; exit 1; }
# A route to the LAN through the router, so isp's connection reaches the
# router's forward chain.
on isp "$bb ip route add 192.168.10.0/24 via 192.168.2.10"
[[ -z $(fetch isp http://192.168.10.5/) ]] || { echo "isp reached lan-host directly" >&2; exit 1; }
until_on router 30 "the forward drop to be logged" "$bb dmesg | $bb grep 'ruix-firewall-forward: IN=wan .*DST=192.168.10.5 .*DPT=80 '"
echo "firewall: isp's direct connection to lan-host is dropped by the router's forward chain, and logged"

# WireGuard with a static preshared key: refused with the wrong key.
deploy router "$work/secrets-router"
deploy isp "$work/secrets-isp-wrong"
until_on isp 120 "wg0" "$wg_on show wg0 peers | $bb grep -q ."
until_on router 120 "wg0" "$wg_on show wg0 peers | $bb grep -q ."
sleep 15
if on isp "$bb ping -c 3 -W 2 10.8.0.1" >/dev/null 2>&1; then
  echo "the tunnel passed traffic with the wrong preshared key" >&2; exit 1
fi
echo "WireGuard: with a preshared key the router does not have, isp's handshake fails and no traffic passes"
deploy isp "$work/secrets-isp"
on isp "/sbin/ruix ctl restart wireguard-wg0"
until_on isp 120 "the tunnel" "$bb ping -c 1 -W 2 10.8.0.1"
[[ $(on router "$wg_on show wg0 preshared-keys" | cut -f2) == "$(cat "$work/secrets-router/wireguard/wg0/isp.psk")" ]] \
  || { echo "the router's preshared key is not the one ruix wireguard peer made" >&2; exit 1; }
[[ $(fetch isp http://192.168.10.5/) == lan-host ]] || { echo "isp cannot reach lan-host through the tunnel" >&2; exit 1; }
echo "WireGuard: with the preshared key from ruix wireguard peer, isp joins wg0 and reaches lan-host through the tunnel (forwarded from wg0 to lan)"

# The router's two-minute lease was renewed all along.
while ((SECONDS - leased_at < 150)); do sleep 5; done
last_end=$(lease_end)
[[ -n $first_end && $last_end -gt $first_end ]] && on router "$bb ip -4 address show wan | $bb grep -q 'inet 192.168.2.10/'" ||
  { echo "the lease was not renewed: it ended at $first_end, now at $last_end" >&2; on router "cat /var/log/ruix/dhcp-wan.log" >&2; exit 1; }
echo "DHCP: the router renewed its two-minute lease (its end moved from $first_end to $last_end) and kept its address"

for m in "${machines[@]}"; do on "$m" "/sbin/ruix ctl poweroff" || true; done
for p in "${pids[@]}"; do for _ in $(seq 1 120); do kill -0 "$p" 2>/dev/null || break; sleep 1; done; done
pids=()
echo "Phase 25 router gate passed"

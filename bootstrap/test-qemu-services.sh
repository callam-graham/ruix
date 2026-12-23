#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 16 and 28 gate, core system services: a QEMU machine declared as an
# operating-system with the ruix channel's service types. Generation A has
# no BusyBox (base-profile); B is the same system with core-profile, whose
# commands are BusyBox.
# - no package of A names BusyBox in its closure;
# - its network comes from DHCP (ruix-net; the initramfs no longer sets an
#   address for version 2 systems);
# - the hardware clock says 2001: steelman starts from the time saved in the
#   image, and ntpd-rs (as the ntp account with only CAP_SYS_TIME) corrects
#   a clock set a day back, over NTS;
# - the system log has a program's and the kernel's messages, and it and
#   the services' logs rotate at their configured sizes;
# - an account has Nushell as its login shell;
# - people logging in over SSH get exactly their account's groups, and sshd's
#   process for connections not yet logged in has only the sshd group;
# - a second disk, /data, is checked by e2fsck and mounted at boot.
# The system comes from a small test channel (a Git repository made here)
# at two commits: generation A boots, B is deployed and switched to, A is
# refused as a downgrade, `ruix system roll-back` returns to A, and
# `ruix system delete-generations` deletes B, pruning its boot entry and
# kernel from the boot partition; a reboot then boots A with /data intact.
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools
#                      and scheme/chains/userland.scm's packages (built or
#                      substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH). Needs network (NTS).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image=$RUIX_QEMU_IMAGE
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
qemu_pid=
cleanup() {
  [[ -z $qemu_pid ]] || { kill -TERM "$qemu_pid" 2>/dev/null; wait "$qemu_pid" 2>/dev/null; } || true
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
deploy_pub=$("$ruix" substitute-key generate gate-deploy-1 --secret-out "$work/deploykey")

# The test channel: its system at two commits.
chan=$work/gatechan
mkdir -p "$chan/scheme/lib"
git -C "$chan" init -q
commit() {  # revision profile
  cat > "$chan/scheme/lib/gate.scm" <<EOF
;; The Phase 16 gate's machine, revision $1.
(import "channel:ruix/scheme/lib/linux-x86_64.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(define gate-profile "$2")
(define gate-definitions (declarations linux-x86_64 image-tools userland))
;; Writes 200-byte lines to its log and to syslog, to show both rotating.
(define chatter
  (simple-service "chatter" steelman-root-service-type
    (list (steelman-service "chatter"
            (list (file-append "dash-0.5.13.6" "/bin/dash") "-c"
                  (string-append
                   "burst() { i=0; while [ \$i -lt 50 ]; do echo chatter-\$i-\$(printf '%0180d' 0); i=\$((i+1)); done; }; "
                   "while :; do burst; burst | " (file-append "util-linux-2.42.4" "/bin/logger") " -t chatter; "
                   (file-append "uutils-coreutils-0.13.0" "/bin/sleep") " 1; done"))
            (user "nobody")))))
(define gate-services
  (list (service dhcp-client-service-type (dhcp-client "eth0"))
        (service ntp-service-type)
        (service syslog-service-type (syslog-configuration 16 2))
        (service openssh-service-type
                 (openssh-configuration gate-profile
                                        (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
        (simple-service "nobody" account-service-type
                        (list (user-group "nogroup" 65534) (user-account "nobody" 65534 "nogroup" "/var/empty")))
        (simple-service "member" account-service-type
                        (list (user-group "staff" 1000) (user-group "extra-a" 1001) (user-group "extra-b" 1002)
                              (user-account "member" 1000 "staff" "/home/member"
                                            (shell "/ruix/current/profile/bin/sh")
                                            (supplementary-groups "extra-a" "extra-b"))
                              (user-account "nu" 1001 "staff" "/home/nu"
                                            (shell (file-append "nushell-0.118.0" "/bin/nu")))))
        (simple-service "revision" etc-service-type (list (etc-file "/etc/ruix/revision" "$1\n")))
        chatter))
EOF
  git -C "$chan" add -A
  git -C "$chan" -c user.name=gate -c user.email=gate@example.org -c commit.gpgsign=false \
    commit -q -m "revision $1"
}
cat > "$work/os.scm" <<EOF
(import "channel:gatechan/scheme/lib/gate.scm")
(operating-system
  (host-name "services")
  (kernel "linux-6.12.121")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list gate-profile))
  (definitions gate-definitions)
  (file-systems
   (list (file-system "/" "LABEL=RUIXROOT" "ext4")
         (file-system "/data" "LABEL=ruixdata" "ext4" (create-mount-point)
                      (check-with (file-append "e2fsprogs-1.47.4" "/sbin/e2fsck")))))
  (authorized-keys (list "$deploy_pub"))
  (service-log-rotation 16384 2)
  (services gate-services))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD:gatechan=$chan"
commit a base-profile
genA=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
commit b core-profile
genB=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
echo "generations: A $genA, B $genB (test channel commits $(git -C "$chan" log --format=%h | tr '\n' ' '))"
"$ruix" system describe "$genB" --store "$store" | grep "channel gatechan"
# A's packages, but for the initramfs's, reach no BusyBox.
mapfile -t a_packages < <("$ruix" system manifest "$genA" --store "$store" |
  python3 -I -c 'import json, sys
m = json.load(sys.stdin)
skip = {m["provenance"][k].split("/bin/")[0].split("/")[-1] for k in ("initrd-busybox", "image-tools")}
print("\n".join("/ruix/store/" + p for p in m["packages"] if p not in skip))')
[[ ${#a_packages[@]} -ge 5 ]] || { echo "A's packages: ${a_packages[*]}" >&2; exit 1; }
"$ruix" closure "${a_packages[@]}" --store "$store" > "$work/closure-a.txt"
grep -q -- "-base-profile-out" "$work/closure-a.txt"
if grep busybox "$work/closure-a.txt"; then echo "A's run-time closure has BusyBox" >&2; exit 1; fi
echo "A's run-time closure: $(wc -l < "$work/closure-a.txt") outputs, no BusyBox"
"$ruix" image "$genA" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 1024
# The data disk.
truncate -s 64M "$work/data.img"
mke2fs -q -t ext4 -L ruixdata -F "$work/data.img"

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
boot() {  # label
  qemu-system-x86_64 "${accel[@]}" -m 1024 -rtc base=2001-01-01T00:00:00 \
    -netdev user,id=net0,hostfwd=tcp::2222-:22 -device e1000,netdev=net0 \
    -drive "file=$image,format=raw,if=ide,index=0" -drive "file=$work/data.img,format=raw,if=ide,index=1" \
    -boot c -display none -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
  qemu_pid=$!
  for _ in $(seq 1 600); do vm true 2>/dev/null && break; sleep 1; done
  vm true || { echo "no SSH (is DHCP working?)" >&2; tail -n 30 "$work/serial-$1.log" >&2; exit 1; }
}
deploy() {  # generation [deploy options]
  local generation=$1; shift
  "$ruix" deploy "$generation" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix "$@"
}
until_vm() {  # seconds description command
  local limit=$1 what=$2; shift 2
  for _ in $(seq 1 "$limit"); do vm "$@" >/dev/null 2>&1 && return; sleep 1; done
  echo "timed out waiting for $what" >&2
  vm "tail -n 20 /var/log/ruix/*.log; /sbin/ruix ctl status" >&2 || true
  exit 1
}

boot first
net=$(vm "ip -4 addr show eth0; ip route; cat /etc/resolv.conf")
grep -q "inet 10.0.2.15/24" <<<"$net" && grep -q "default via 10.0.2.2" <<<"$net" \
  && grep -q "nameserver 10.0.2.3" <<<"$net" || { echo "DHCP: $net" >&2; exit 1; }
echo "network: 10.0.2.15/24 via 10.0.2.2, DNS 10.0.2.3, all from DHCP"
# sshd's groups. A connection left open before logging in is served by a
# process of the sshd account (uid 74).
member=$(ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" member@127.0.0.1 "id -u; id -G") ||
  { vm "tail -n 20 /var/log/ruix/sshd.log" >&2; exit 1; }
[[ $member == $'1000\n1000 1001 1002' ]] || { echo "member's ids over SSH: $member" >&2; exit 1; }
root_groups=$(vm "id -G")
[[ $root_groups == 0 ]] || { echo "root's groups over SSH: $root_groups" >&2; exit 1; }
nu=$(ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" nu@127.0.0.1 'version | get version | print; [1 2 3] | math sum | print; ^id -un')
[[ $nu == $'0.118.0\n6\nnu' ]] || { echo "Nushell login: $nu" >&2; exit 1; }
echo "nu logs in with Nushell $(head -n1 <<<"$nu")"
exec 9<>/dev/tcp/127.0.0.1/2222
sleep 3
preauth=$(vm 'for p in /proc/[0-9]*; do
    grep -q "^Uid:[[:space:]]*74[[:space:]]" $p/status 2>/dev/null && grep -E "^(Uid|Gid|Groups):" $p/status
  done; grep -l setgroups-shim /proc/[0-9]*/maps 2>/dev/null; true')
exec 9>&-
[[ $(awk '/^Groups:/ { print $2, NF - 1 }' <<<"$preauth" | sort -u) == "74 1" ]] && ! grep -q maps <<<"$preauth" ||
  { echo "sshd before login: $preauth" >&2; exit 1; }
echo "sshd: member logs in with groups 1000 1001 1002, root with 0; before login sshd runs as uid 74 with only group 74"
year=$(vm "date -u +%Y")
[[ $year -ge 2026 ]] || { echo "the clock started in $year, not at the image's time" >&2; exit 1; }
until_vm 300 "ntpd to synchronise" "ntp-ctl --config /etc/ntpd-rs/ntp.toml status | grep -E 'Stratum:[[:space:]]+[1-9]$'"
vm "/sbin/ruix ctl stop ntpd; date -u -s '@$(($(date +%s) - 86400))' > /dev/null"
[[ $(vm "date -u +%s") -lt $(($(date +%s) - 80000)) ]] || { echo "could not set the clock back" >&2; exit 1; }
vm "/sbin/ruix ctl start ntpd"
corrected=
for _ in $(seq 1 300); do
  off=$(($(vm "date -u +%s") - $(date +%s)))
  [[ ${off#-} -le 5 ]] && { corrected=1; break; }
  sleep 1
done
[[ -n $corrected ]] || { echo "the clock is still $off seconds off" >&2; vm "tail -n 30 /var/log/ruix/ntpd.log" >&2; exit 1; }
ntp=$(vm 'for p in /proc/[0-9]*; do
    tr "\0" " " < $p/cmdline 2>/dev/null | grep -q "ntp-daemon" && grep -E "^(Uid|CapEff|CapBnd):" $p/status
  done; true')
grep -q "Uid:[[:space:]]*123[[:space:]]" <<<"$ntp" && grep -q "CapBnd:[[:space:]]*0000000002000000" <<<"$ntp" \
  || { echo "ntpd: $ntp" >&2; exit 1; }
vm "grep -c 'mode = \"nts\"' /etc/ntpd-rs/ntp.toml" | grep -qx 5
echo "NTS: with a hardware clock of 2001 the machine started in $year; set back a day, ntpd-rs corrected it to within ${off#-} s; it runs as uid 123 with only CAP_SYS_TIME"
data=$(vm "grep ' /data ' /proc/mounts; echo kept > /data/survivor")
grep -q "^/dev/sd[a-z] /data ext4" <<<"$data" || { echo "/data: $data" >&2; exit 1; }
grep -q "ruixdata: clean" "$work/serial-first.log" || { echo "no e2fsck report on the console" >&2; exit 1; }
echo "file systems: /data ($(cut -d' ' -f1 <<<"$data"), ext4) checked by e2fsck and mounted"
# In one command: chatter fills the three 16 KiB files within seconds.
cat > "$work/log-check" <<'CHECK'
echo gate-kernel-message > /dev/kmsg
logger -p auth.warning -t gate "a program's message"
sleep 1
grep -h -E '^[0-9TZ:-]+ [a-z]+\.[a-z]+ (kernel: )?gate-kernel-message' /var/log/messages* | tail -n 1
grep -h "auth.warn gate: a program's message" /var/log/messages* | tail -n 1
CHECK
for _ in 1 2 3 4 5; do
  messages=$(vm "$(cat "$work/log-check")")
  [[ $(wc -l <<<"$messages") == 2 ]] && break
done
[[ $(wc -l <<<"$messages") == 2 ]] || { echo "system log: $messages" >&2; vm "tail -n 3 /var/log/messages" >&2; exit 1; }
echo "system log: $(tr '\n' ';' <<<"$messages")"
until_vm 240 "the logs to rotate" "[ -e /var/log/ruix/chatter.log.2 ] && [ -e /var/log/messages.2 ]"
logs=$(vm "ls -ln /var/log/ruix/chatter.log* /var/log/messages*")
echo "$logs"
vm "[ ! -e /var/log/ruix/chatter.log.3 ] && [ ! -e /var/log/messages.3 ]"
awk '/chatter.log|messages/ && $5 > 17000 { bad = 1 } END { exit bad }' <<<"$logs" || { echo "a log exceeded 16 KiB" >&2; exit 1; }
echo "logs: chatter's log and /var/log/messages rotated at 16 KiB keeping 2"

deploy "$genB" | tee "$work/deploy-b.txt"
[[ $(vm "/bin/busybox cat /etc/ruix/revision") == b ]]
[[ $(vm "/bin/busybox readlink -f /bin/sh") == *-busybox-1.38.0-out/bin/busybox ]]
until_vm 30 "sshd, which the switch restarts" true
echo "deployed and switched to B, the generation with BusyBox"
if deploy "$genA" > "$work/deploy-a.txt" 2>&1; then echo "the downgrade to A was not refused" >&2; exit 1; fi
grep -q "not a descendant" "$work/deploy-a.txt" || { cat "$work/deploy-a.txt" >&2; exit 1; }
echo "deploying A over B is refused: $(grep -o 'channel gatechan: [^;]*' "$work/deploy-a.txt" | head -n1)"
vm "/sbin/ruix system list-generations" | tee "$work/list.txt"
grep -q "(current)" "$work/list.txt"
vm "/sbin/ruix system roll-back" | tee "$work/rollback.txt"
grep -q "rolled back to generation 1" "$work/rollback.txt"
until_vm 30 "sshd, which the switch restarts" true
[[ $(vm "cat /etc/ruix/revision; cat /data/survivor") == $'a\nkept' ]]
vm "[ ! -e /bin/busybox ]"
echo "rolled back to A, without BusyBox; /data kept"
if vm "/sbin/ruix system delete-generations 1" 2>/dev/null; then echo "deleted the current generation" >&2; exit 1; fi
vm "/sbin/ruix system delete-generations 2" | tee "$work/delete.txt"
grep -q "removed 1 entr(ies) and 1 kernel(s)" "$work/delete.txt"
boot_files=$(vm "mkdir -p /mnt/boot && mount -t vfat /dev/sda1 /mnt/boot && cat /mnt/boot/syslinux.cfg && ls /mnt/boot; umount /mnt/boot")
if grep -q "${genB}" <<<"$boot_files" || grep -q "vmlinuz-${genB:0:12}" <<<"$boot_files"; then
  echo "B is still on the boot partition: $boot_files" >&2; exit 1
fi
grep -q "DEFAULT $genA" <<<"$boot_files"
[[ $(vm "/sbin/ruix system list-generations" | wc -l) == 1 ]]
echo "deleted B: its boot entry and kernel are gone; A is the default"

vm "/sbin/ruix ctl reboot" || true
for _ in $(seq 1 120); do kill -0 "$qemu_pid" 2>/dev/null || break; sleep 1; done
wait "$qemu_pid" 2>/dev/null || true
qemu_pid=
grep -q 'steelman: root file system remounted read-only' "$work/serial-first.log"
boot second
[[ $(vm "cat /etc/ruix/revision; cat /data/survivor") == $'a\nkept' ]]
echo "rebooted into A with /data intact"
vm "/sbin/ruix ctl poweroff" || true
for _ in $(seq 1 120); do kill -0 "$qemu_pid" 2>/dev/null || break; sleep 1; done
echo "Phase 16 and 28 services gate passed"

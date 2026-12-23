#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 27 gate, the graphical desktop: a QEMU machine with a virtio GPU
# (no 3D: Mesa's softpipe renders, with (niri-software-rendering)), the
# desktop kernel, seatd and greetd.
# - greetd's text greeter (agreety) asks for a name and password on the
#   first virtual terminal; the keys are typed through QEMU's monitor
#   (sendkey), as a person would type them.
# - greetd starts niri for alice; niri's configuration starts foot.
# - niri and foot run as alice (checked over SSH), and a screenshot of the
#   screen (QEMU's screendump) shows the terminal: it is saved as
#   $RUIX_DESKTOP_SCREENSHOT (PNG), and a window must cover at least 5%
#   of niri's background.
# - Step 5: D-Bus's system bus runs, and the session has a bus of its own;
#   PipeWire, its PulseAudio server and WirePlumber run as alice, and
#   WirePlumber finds the machine's sound card (QEMU's Intel HDA), whose
#   device files belong to the audio group; an X program (xkbcomp,
#   reading the display's keymap), typed into foot, reaches Xwayland
#   through xwayland-satellite.
# - alice changes their own password with passwd (set-user-ID, from
#   /run/privileged/bin), typed into foot; after `ruix system switch` to a
#   new generation and a reboot, the new password logs in.
#
#   RUIX_SOURCE_STORE  a store holding the desktop chain
#                      (scheme/chains/desktop.scm), the R2.12 system, the
#                      desktop kernel and the R6 image tools
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 here
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_DESKTOP_SCREENSHOT (default $RUIX_QEMU_IMAGE.png),
# RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static builds need
# x86_64-linux-musl-gcc on PATH).
need() { [[ -n ${!1:-} ]] || { echo "set $1 (see the header of $0)" >&2; exit 2; }; }
need RUIX_SOURCE_STORE; need RUIX_BWRAP; need RUIX_QEMU_IMAGE
source_store=$(realpath "$RUIX_SOURCE_STORE")
image=$RUIX_QEMU_IMAGE
screenshot=${RUIX_DESKTOP_SCREENSHOT:-$image.png}
[[ ! -e "$image" ]] || { echo "refusing to overwrite $image" >&2; exit 2; }
work=$(mktemp -d)
pid=
cleanup() {
  [[ -n $pid ]] && { kill -TERM "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; } || true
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

first_password=first-secret
second_password=second-secret
hash=$(openssl passwd -6 -salt ruixgate "$first_password")
deploy_pub=$("$ruix" substitute-key generate gate-deploy-1 --secret-out "$work/deploykey")

system() {  # host name
  cat > "$work/os-$1.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-desktop.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/session.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/accounts.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/accounts.scm")
(import "channel:ruix/scheme/lib/services/hardware.scm")
(import "channel:ruix/scheme/lib/services/desktop.scm")
(operating-system
  (host-name "$1")
  (kernel "linux-6.12.121-desktop")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "desktop-profile"))
  (definitions linux-desktop image-tools session accounts userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (groups (list (user-group "users" 100) (user-group "audio" 63)))
  (users (list (user-account "alice" 1000 "users" "/home/alice"
                             (shell "/ruix/current/profile/bin/sh")
                             (supplementary-groups "seat" "audio")
                             (password "$hash"))))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service kernel-modules-service-type
                  (kernel-modules-configuration "linux-6.12.121-desktop"
                    (device-group "snd" "audio")))
         (service seatd-service-type)
         (service dbus-service-type)
         (service account-programs-service-type)
         (service greetd-service-type
                  (greetd-configuration
                   (greetd-users "alice")
                   (session-pipewire)
                   (niri-software-rendering)
                   (niri-config "spawn-at-startup \"foot\"
hotkey-overlay { skip-at-startup; }
prefer-no-csd
")))
         (service openssh-service-type
                  (openssh-configuration "desktop-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")"))))))
EOF
}
system desktop-a
system desktop-b
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen_a=$("$ruix" system build "$work/os-desktop-a.scm" --store "$store" | tail -n1)
gen_b=$("$ruix" system build "$work/os-desktop-b.scm" --store "$store" | tail -n1)
echo "generations: A $gen_a, B $gen_b"
"$ruix" image "$gen_a" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 3072

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
monitor() {  # one QEMU monitor command
  python3 -I - "$work/monitor.sock" "$1" <<'PY'
import socket, sys, time
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.settimeout(2)
try:
    s.recv(4096)
except OSError:
    pass
s.sendall(sys.argv[2].encode() + b"\n")
time.sleep(0.3)
s.close()
PY
}
type_line() {  # type a line on the machine's keyboard
  local text=$1 i c key
  for ((i = 0; i < ${#text}; i++)); do
    c=${text:i:1}
    case $c in
      -) key=minus ;;
      _) key=shift-minus ;;
      ' ') key=spc ;;
      .) key=dot ;;
      /) key=slash ;;
      '>') key=shift-dot ;;
      '$') key=shift-4 ;;
      [A-Z]) key=shift-${c,} ;;
      *) key=$c ;;
    esac
    monitor "sendkey $key"
  done
  monitor "sendkey ret"
}
boot=0
start() {  # boot; wait for SSH
  boot=$((boot + 1))
  qemu-system-x86_64 "${accel[@]}" -m 2048 -smp 2 \
    -netdev "user,id=net0,hostfwd=tcp::2222-:22" -device e1000,netdev=net0 \
    -drive "file=$image,format=raw,if=ide,index=0" -boot c \
    -vga none -device virtio-gpu-pci,xres=1280,yres=800 -device virtio-keyboard-pci \
    -audiodev none,id=snd0 -device intel-hda -device hda-duplex,audiodev=snd0 \
    -display none -serial "file:$work/serial-$boot.log" \
    -monitor "unix:$work/monitor.sock,server,nowait" -no-reboot &
  pid=$!
  for _ in $(seq 1 900); do vm true 2>/dev/null && return; kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  echo "boot $boot: no SSH" >&2; tail -n 40 "$work/serial-$boot.log" >&2; exit 1
}
stop() {  # power off and wait for QEMU to exit
  vm "/sbin/ruix ctl poweroff" >/dev/null 2>&1 || true
  for _ in $(seq 1 120); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
  pid=
}
processes() {  # each process's account and command line
  vm 'stat -c "%n %U" /proc/[0-9]*; grep -a -H . /proc/[0-9]*/cmdline | tr "\0" " "' 2>/dev/null |
    awk '/^\/proc\/[0-9]+ / { user[$1] = $2; next }
         { at = index($0, "/cmdline:"); sub(/ +$/, ""); print user[substr($0, 1, at - 1)], substr($0, at + 9) }'
}
wait_for() {  # pattern seconds: wait until a process matches
  for _ in $(seq 1 "$2"); do processes | grep -q -- "$1" && return 0; sleep 2; done
  return 1
}
login() {  # password: log alice in at the greeter
  wait_for "agreety" 300 || { echo "no greeter"; processes; vm "/sbin/ruix ctl status"; exit 1; } >&2
  sleep 5
  type_line alice
  sleep 3
  type_line "$1"
}

start
vm "/sbin/ruix ctl status" | tee "$work/status-1.txt"
grep -q '^seatd Running' "$work/status-1.txt" || { echo "seatd is not running" >&2; exit 1; }
grep -q '^greetd Running' "$work/status-1.txt" || { echo "greetd is not running" >&2; exit 1; }
grep -q '^dbus Running' "$work/status-1.txt" ||
  { echo "dbus is not running"; vm "tail -n 30 /var/log/ruix/dbus.log /var/log/ruix/activation.log"; exit 1; } >&2
login "$first_password"
wait_for "^alice .*niri" 300 || { echo "niri did not start"; processes; vm "ls -l /run/user/alice; tail -n 40 /run/user/alice/session.log /var/log/ruix/greetd.log"; exit 1; } >&2
wait_for "^alice .*foot" 300 || { echo "foot did not start"; processes; exit 1; } >&2
echo "login: agreety took alice's name and password; greetd started niri as alice, and niri started foot"
processes | grep -E "seatd|greetd|niri|foot"
sleep 20
monitor "screendump $work/screen.ppm"
sleep 2
python3 -I - "$work/screen.ppm" "$screenshot" <<'PY'
import struct, sys, zlib
data = open(sys.argv[1], "rb").read()
parts = data.split(maxsplit=4)
assert parts[0] == b"P6", parts[0]
width, height, pixels = int(parts[1]), int(parts[2]), parts[4]
assert len(pixels) >= width * height * 3, "short screendump"
counts = {}
for i in range(0, width * height * 3, 3):
    colour = pixels[i:i + 3]
    counts[colour] = counts.get(colour, 0) + 1
shares = sorted((n / (width * height) for n in counts.values()), reverse=True)
rows = b"".join(b"\0" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))
def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
       + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))
open(sys.argv[2], "wb").write(png)
print(f"screenshot: {width}x{height}, {len(counts)} colours; the largest areas cover "
      f"{shares[0]:.0%} and {shares[1] if len(shares) > 1 else 0:.0%}; saved as {sys.argv[2]}")
# niri's background alone fills the screen; a terminal window covers a
# good part of it with its own background.
assert shares[0] < 0.95 and len(shares) > 1 and shares[1] >= 0.05, "no window on the screen"
PY

# Step 5: the session's bus, PipeWire, the sound card, X programs.
wait_for "^alice .*dbus-daemon" 60 || { echo "the session has no bus"; processes; exit 1; } >&2
for program in "bin/pipewire\$" wireplumber "pipewire -c pipewire-pulse.conf"; do
  wait_for "^alice .*$program" 120 || { echo "$program is not running"; processes; vm "cat /run/user/alice/session.log"; exit 1; } >&2
done
vm "ls -l /dev/snd" | tee "$work/snd.txt"
grep -q "audio.*pcmC0D0p" "$work/snd.txt" ||
  { echo "the sound card's device files are not the audio group's"
    vm "cat /proc/modules | grep -i snd; dmesg | grep -i -E 'snd|hda|sound'; grep audio /etc/group; tail -n 20 /var/log/ruix/kernel-modules.log"
    exit 1; } >&2
type_line "wpctl status > /tmp/wpctl.txt"
sleep 10
vm "cat /tmp/wpctl.txt" | tee "$work/wpctl.txt"
grep -q "Sinks:" "$work/wpctl.txt" && grep -qi "analog" "$work/wpctl.txt" ||
  { echo "WirePlumber found no sound card"; vm "cat /run/user/alice/session.log"; exit 1; } >&2
echo "sound: PipeWire, its PulseAudio server and WirePlumber run as alice; WirePlumber found the sound card"
type_line "xkbcomp \$DISPLAY /tmp/x11-keymap.xkb"
wait_for "^alice .*Xwayland" 120 || { echo "Xwayland did not start"; processes; vm "cat /run/user/alice/session.log"; exit 1; } >&2
sleep 10
vm "grep -q xkb_keymap /tmp/x11-keymap.xkb" ||
  { echo "the X program got no keymap"; processes; vm "cat /run/user/alice/session.log"; exit 1; } >&2
processes | grep -E "dbus-daemon|pipewire|wireplumber|xwayland-satellite|Xwayland"
echo "X11: xkbcomp read the display's keymap through xwayland-satellite and Xwayland"

# alice changes their own password; it survives a new generation and a
# reboot.
type_line "passwd"
sleep 3
type_line "$first_password"
sleep 3
type_line "$second_password"
sleep 3
type_line "$second_password"
sleep 10
vm "grep -q '^alice:\\\$6\\\$ruixgate' /etc/shadow" &&
  { echo "alice's passwd did not change the password"; vm "ls -l /run/privileged/bin"; exit 1; } >&2
echo "passwd: alice changed their own password"
type_line "su -c whoami alice > /tmp/su.txt"
sleep 4
type_line "$second_password"
sleep 6
[[ $(vm "cat /tmp/su.txt; /run/privileged/bin/su -c whoami alice") == $'alice\nalice' ]] ||
  { echo "su did not run a command"; vm "cat /tmp/su.txt; ls -l /run/privileged/bin"; exit 1; } >&2
echo "su: asks alice for the new password, and root for none"
vm "[ ! -e /bin/busybox ]"
"$ruix" deploy "$gen_b" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
  --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
  --ssh-option LogLevel=ERROR --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix \
  > "$work/deploy.txt" 2>&1 || { cat "$work/deploy.txt" >&2; exit 1; }
grep -q "switched from $gen_a to $gen_b" "$work/deploy.txt" || { cat "$work/deploy.txt" >&2; exit 1; }
vm "grep -q '^alice:\\\$6\\\$ruixgate' /etc/shadow" &&
  { echo "the switch restored the declared password" >&2; exit 1; }
stop
start
[[ $(vm "hostname") == desktop-b ]] || { echo "the new generation did not boot" >&2; exit 1; }
login "$second_password"
wait_for "^alice .*niri" 300 || { echo "the changed password did not log in after the reboot"; processes; exit 1; } >&2
echo "passwords: alice's own passwd change survived ruix system switch and a reboot into the new generation"
stop
echo "Phase 27 desktop gate passed"

#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# SurrealDB's gate (roadmap, "SurrealDB"): a QEMU machine (the server
# kernel) with surrealdb-service-type under steelman as PID 1 and root:
# - the database waits for its root password, a secret sent by `ruix deploy
#   --secrets`, which is in no process's arguments, not in the image and
#   not in the store's generations;
# - it runs as its own account without capabilities, in its container,
#   under its memory limit, listening only on loopback;
# - queries without a password, or with a wrong one, are refused;
# - an app in a container of its own, with a user of its own database and
#   that password as its own secret, writes a record each time it starts,
#   and may not read another namespace;
# - the records survive a restart of the service, its being killed, and a
#   reboot of the machine.
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, base-profile and
#                      surrealdb-4.0.2 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH).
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
deploy_pub=$("$ruix" substitute-key generate surrealdb-deploy-1 --secret-out "$work/deploykey")
password() { head -c 24 /dev/urandom | base64 | tr -d '/+=' | head -c 24; }
root_password="$(password) \"\\\$x" # a space, a quote, a backslash and a dollar
app_password=$(password)
mkdir -p "$work/secrets/surrealdb" "$work/secrets/app"
printf '%s' "$root_password" > "$work/secrets/surrealdb/root" # no newline
printf '%s\n' "$app_password" > "$work/secrets/app/db"

cat > "$work/os.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/surrealdb.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/surrealdb.scm")
;; An app: adds a visit when it starts and logs their number, then tries
;; another namespace. It retries until its user has been defined.
(define app-script
  "read -r SURREAL_PASS < /run/secrets/app/db; export SURREAL_PASS
query() { echo \"\$1\" | \$SURREAL sql --endpoint ws://127.0.0.1:8000 --username app --auth-level database --ns app --db app --json --hide-welcome; }
until out=\$(query 'CREATE visit RETURN NONE; SELECT count() FROM visit GROUP ALL;' 2>&1) && case \$out in *count*) true;; *) false;; esac; do \$BUSYBOX sleep 2; done
echo \"visits: \$out\"
echo \"other: \$(query 'USE NS main DB main; SELECT * FROM private;' 2>&1)\"
exec \$BUSYBOX sleep 100000")
(define app
  (list (simple-service "app" steelman-root-service-type
          (list (steelman-service "app"
                  (list (file-append "dash-0.5.13.6" "/bin/dash") "-c" app-script)
                  (user "app") (secrets "/run/secrets/app/db")
                  (environment-variables
                   (list (list "SURREAL" (file-append "surrealdb-4.0.2" "/bin/surreal"))
                         (list "BUSYBOX" (file-append "busybox-1.38.0" "/bin/busybox"))))
                  (container (host-network)))))
        (simple-service "app-account" account-service-type
          (list (user-group "app" 970) (user-account "app" 970 "app" "/var/empty")))
        (simple-service "app-secret" secret-service-type
          (list (secret "/run/secrets/app/db" "app" "app" 256)))))
(operating-system
  (host-name "database")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools surrealdb userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (append
    (list (service dhcp-client-service-type (dhcp-client "eth0"))
          (service openssh-service-type
                   (openssh-configuration "base-profile"
                                          (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
          (service surrealdb-service-type))
    app)))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
"$ruix" image "$gen" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 2048

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
fail() {
  echo "$1" >&2
  vm 'for f in surrealdb app; do echo "== $f"; tail -n 25 /var/log/ruix/$f.log; done; /sbin/ruix ctl status' >&2 || true
  exit 1
}
boot() {  # label
  qemu-system-x86_64 "${accel[@]}" -m 2048 -smp 2 \
    -netdev user,id=net0,hostfwd=tcp::2222-:22 -device e1000,netdev=net0 \
    -drive "file=$image,format=raw,if=ide,index=0" -boot c -display none \
    -serial "file:$work/serial-$1.log" -monitor none -no-reboot &
  qemu_pid=$!
  for _ in $(seq 1 600); do vm true 2>/dev/null && return; sleep 1; done
  echo "no SSH" >&2; tail -n 30 "$work/serial-$1.log" >&2; exit 1
}
stop() {  # reboot|poweroff
  vm "/sbin/ruix ctl $1" >/dev/null 2>&1 || true
  for _ in $(seq 1 120); do kill -0 "$qemu_pid" 2>/dev/null || { wait "$qemu_pid" || true; qemu_pid=; return; }; sleep 1; done
  echo "the machine did not stop ($1)" >&2; exit 1
}
deploy() {
  "$ruix" deploy "$gen" --target root@127.0.0.1 --port 2222 --identity "$work/clientkey" \
    --ssh-option StrictHostKeyChecking=no --ssh-option UserKnownHostsFile=/dev/null \
    --ssh-option LogLevel=ERROR --ssh-option HostKeyAlgorithms=ssh-mldsa44-ed25519 \
    --secret-key "$work/deploykey" --store "$store" --remote-ruix /sbin/ruix \
    --secrets "$work/secrets" > "$work/deploy.txt" || { cat "$work/deploy.txt" >&2; fail "deploy"; }
}
# A query as `user` (none: a guest) with the password on standard input,
# through the machine's `surreal`, as an administrator would.
query() {  # user password query
  local as=; [[ -z $1 ]] || as='IFS= read -r SURREAL_PASS; export SURREAL_PASS;'
  { [[ -z $1 ]] || printf '%s\n' "$2"; printf '%s\n' "$3"; } |
    vm "$as /sbin/surreal sql --endpoint ws://127.0.0.1:8000 ${1:+--username $1} --ns main --db main --json --hide-welcome" 2>&1 || true
}
up() {
  for _ in $(seq 1 180); do
    query root "$root_password" 'RETURN "signed-in";' | grep -q signed-in && return; sleep 1
  done
  fail "SurrealDB does not answer"
}
visits() {  # expected number: the app's last start saw it
  for _ in $(seq 1 180); do
    vm 'grep "^.*visits: " /var/log/ruix/app.log | tail -n 1' 2>/dev/null | grep -q "\"count\":$1}" && return; sleep 1
  done
  fail "the app did not count $1 visit(s)"
}
waits() {
  vm '/sbin/ruix ctl status' > "$work/status.txt"
  grep -q '^surrealdb .*secret /run/secrets/surrealdb/root is missing' "$work/status.txt" \
    || fail "SurrealDB should wait for its password"
}
server='for p in /proc/[0-9]*; do case "$(readlink $p/exe)" in */bin/surreal)
  case "$(tr "\0" " " < $p/cmdline)" in *" start "*) echo ${p#/proc/};; esac;; esac; done'

boot first
waits
echo "first boot: SurrealDB waits for its root password"
deploy
up
state=$(vm "pid=\$($server); grep -E '^(Uid|CapEff|CapBnd|NoNewPrivs|Seccomp):' /proc/\$pid/status
  echo \"state \$(ls -lnd /var/lib/surrealdb)\"; echo \"secret \$(ls -ln /run/secrets/surrealdb/root)\"
  echo \"memory.max \$(cat /sys/fs/cgroup/services/surrealdb/memory.max)\"
  echo \"memory.current \$(cat /sys/fs/cgroup/services/surrealdb/memory.current)\"
  grep -h ':1F40 ' /proc/net/tcp /proc/net/tcp6 | grep ' 0A ' | sed 's/^/listen /'")
echo "$state"
for expected in 'Uid:[[:space:]]*952[[:space:]]' 'CapEff:.*0000000000000000' 'CapBnd:.*0000000000000000' \
    'NoNewPrivs:.*1' 'Seccomp:.*2' 'state drwx------.* 952 *952 ' 'secret -r--------.* 952 *952 ' \
    'memory.max 1073741824' 'listen .* 0100007F:1F40 '; do
  grep -q "$expected" <<<"$state" || fail "expected '$expected'"
done
[[ $(grep -c '^listen' <<<"$state") == 1 ]] || fail "listens on more than loopback"
echo "SurrealDB runs as uid 952 in its container, on 127.0.0.1:8000 only"
vm 'cat /proc/[0-9]*/cmdline 2>/dev/null | tr "\0" "\n"' > "$work/arguments.txt"
grep -q surrealkv "$work/arguments.txt" || fail "no process arguments"
! grep -qF -e "$root_password" -e "$app_password" "$work/arguments.txt" || fail "a password is in a process's arguments"

for refused in "guest" "wrong"; do
  if [[ $refused == guest ]]; then reply=$(query "" "" 'INFO FOR ROOT;')
  else reply=$(query root "wrong-$app_password" 'INFO FOR ROOT;'); fi
  ! grep -q '"users"' <<<"$reply" && grep -qiE 'not allowed|authentication|permission' <<<"$reply" \
    || fail "$refused: $reply"
  echo "$refused: $(tail -n 1 <<<"$reply" | cut -c1-120)"
done
query root "$root_password" 'INFO FOR ROOT;' | grep -q '"users"' || fail "root cannot read"

# A record of the administrator's, in another namespace than the app's.
query root "$root_password" 'CREATE private SET v = "not-for-the-app"; SELECT * FROM private;' | grep -q not-for-the-app \
  || fail "root cannot write"
query root "$root_password" "DEFINE NAMESPACE app; USE NS app; DEFINE DATABASE app; USE NS app DB app; DEFINE USER app ON DATABASE PASSWORD '$app_password' ROLES EDITOR;" > "$work/define.txt"
# `surreal sql` saves no history: it would hold the app's password.
! vm 'find / -xdev -name history.txt' | grep . || fail "surreal sql saved its history"
visits 1
echo "the app, in its own container with its own user, wrote its first record"
other=
for _ in $(seq 1 60); do other=$(vm 'grep "other: " /var/log/ruix/app.log | tail -n 1'); [[ -z $other ]] || break; sleep 1; done
grep -q "don't have permission to change to the main namespace" <<<"$other" \
  || fail "the app was not refused another namespace: $other"
! vm 'cat /var/log/ruix/app.log' | grep -q not-for-the-app || fail "the app read another namespace"
echo "the app in another namespace: $(cut -c1-120 <<<"$other")"

vm '/sbin/ruix ctl restart surrealdb' | grep -q '^ok' || fail "restart"
up
vm '/sbin/ruix ctl restart app' | grep -q '^ok' || fail "restart app"
visits 2
echo "after restarting SurrealDB: both records are there"
vm "kill -KILL \$($server)"
sleep 2
up
vm '/sbin/ruix ctl restart app' | grep -q '^ok' || fail "restart app"
visits 3
echo "after killing SurrealDB: steelman restarted it, all three records are there"

stop reboot
for secret in "$root_password" "$app_password"; do
  ! grep -a -qF -e "$secret" "$image" || { echo "a password is on the disk" >&2; exit 1; }
  ! grep -r -qF -e "$secret" "$store"/store/*-generation 2>/dev/null || { echo "a password is in the store" >&2; exit 1; }
done
echo "after the reboot: neither password is on the disk or in the store"
boot second
waits
deploy
up
visits 4
echo "after the reboot: the records are there"
stop poweroff
echo "SurrealDB gate passed"

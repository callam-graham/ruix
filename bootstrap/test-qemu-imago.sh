#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# imago's gate: a QEMU machine (the server kernel) with imago-service-type
# behind the reverse proxy, under steelman as PID 1 and root:
# - imago waits for its administrator's password, a secret sent by `ruix
#   deploy --secrets`;
# - it runs as its own account without capabilities, in its container
#   without a network, under its memory limit; its state is private;
# - through the proxy (TLS, a test CA) the web interface is served, and
#   nobody sees anything without signing in;
# - a photo uploaded over HTTPS gets a preview, and its file is what was sent;
# - photos in a library are found once their user exists, and are not touched;
# - `imago-import` on the machine copies an Immich library from a backup
#   (its directory and a dump of its database), over HTTPS;
# - all of it survives a restart, imago's being killed, and a reboot.
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, base-profile, ruix-web-0.1.0,
#                      imago-0.1.0 and imago-web-0.1.0 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH). Needs curl, openssl, python3.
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
deploy_pub=$("$ruix" substitute-key generate imago-deploy-1 --secret-out "$work/deploykey")
password() { head -c 24 /dev/urandom | base64 | tr -d '/+=' | head -c 24; }
admin_password=$(password)
ann_password=$(password)
mkdir -p "$work/secrets/imago" "$work/secrets/acme"
printf 'not-a-token\n' > "$work/secrets/acme/cloudflare-token" # never used: the certificate is new
printf '%s\n' "$admin_password" > "$work/secrets/imago/admin"

# A test CA and the proxy's certificate for app.test.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 90 \
  -subj /CN=gate-ca -keyout "$work/ca.key" -out "$work/ca.pem" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=app.test \
  -keyout "$work/app.key" -out "$work/app.csr" 2>/dev/null
printf 'subjectAltName=DNS:app.test\n' > "$work/app.ext"
openssl x509 -req -in "$work/app.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" \
  -CAcreateserial -days 90 -extfile "$work/app.ext" -out "$work/app.pem" 2>/dev/null
# PEM lines joined with \n for printf in the machine's activation.
pem() { awk '{printf "%s\\\\n", $0}' "$1"; }

# Photos: one picture, told apart by what follows it.
photo() { base64 -d <<<"/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQH/wAALCAAwAEABAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AAAAAAAAAAAAAAAAA/9k="; printf '%s' "$1"; }
photos="$work/photos"
mkdir -p "$photos/older/2019" "$photos/immich/upload/u1/aa" "$photos/immich/backups"
photo older > "$photos/older/2019/older.jpg"
photo uploaded > "$photos/uploaded.jpg"
photo immich > "$photos/immich/upload/u1/aa/beach.jpg"
immich_sum=$(sha1sum "$photos/immich/upload/u1/aa/beach.jpg" | cut -d' ' -f1)
{
  printf 'COPY public."user" (id, name, email) FROM stdin;\nu1\tAnn\tann@example.org\n\\.\n'
  printf 'COPY public.asset (id, "ownerId", "originalPath", checksum, "originalFileName", visibility, "isFavorite", "deletedAt", "fileCreatedAt", "fileModifiedAt", "localDateTime") FROM stdin;\n'
  printf 'beach\tu1\t/data/upload/u1/aa/beach.jpg\t\\\\x%s\tbeach.jpg\ttimeline\tt\t\\N\t%s\t%s\t%s\n\\.\n' \
    "$immich_sum" '2021-07-01 10:00:00+00' '2021-07-01 10:00:00+00' '2021-07-01 12:00:00+00'
  printf 'COPY public.asset_exif ("assetId", description) FROM stdin;\nbeach\tLow tide\n\\.\n'
  printf 'COPY public.album (id, "albumName", description, "deletedAt") FROM stdin;\na1\tTrip\t\t\\N\n\\.\n'
  printf 'COPY public.album_user ("albumId", "userId", role) FROM stdin;\na1\tu1\towner\n\\.\n'
  printf 'COPY public.album_asset ("albumId", "assetId") FROM stdin;\na1\tbeach\n\\.\n'
} | gzip > "$photos/immich/backups/immich-db-backup-20261201T020000-v4.0.1-pg14.sql.gz"

cat > "$work/os.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/imago.scm")
(import "channel:ruix/scheme/lib/ruix-web.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/web.scm")
(import "channel:ruix/scheme/lib/services/imago.scm")
(define bb (file-append "busybox-1.38.0" "/bin/busybox"))
;; The proxy's certificate, as ruix-acme would have written it.
(define test-certificate
  (simple-service "test-certificate" activation-service-type
    (list (activation-program "test-certificate"
            (list bb "sh" "-c"
                  (string-append
                   "B=" bb "; d=/var/lib/acme/certificates/web; \$B mkdir -p \$d && "
                   "\$B printf '$(pem "$work/app.pem")' > \$d/fullchain.pem && "
                   "\$B printf '$(pem "$work/app.key")' > \$d/privkey.pem && "
                   "\$B printf 'app.test\\\\n' > \$d/domains && "
                   "\$B chown -R acme:acme \$d && \$B chmod 750 \$d && \$B chmod 640 \$d/*"))))))
(operating-system
  (host-name "photos")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "base-profile"))
  (definitions linux-server image-tools ruix-web imago userland)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (authorized-keys (list "$deploy_pub"))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service openssh-service-type
                  (openssh-configuration "base-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         (service acme-service-type
                  (acme-configuration "" (list (acme-certificate "web" (list "app.test")))))
         test-certificate
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "app.test" (unix-backend "/run/imago" "http.sock")))))
         (simple-service "older-photos" activation-service-type
           (list (create-directory "/srv/older" 493)))
         (service imago-service-type
                  (imago-configuration
                   (list (imago-library "Ann" "/srv/older"))
                   (imago-photos "/srv/imago"))))))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
"$ruix" image "$gen" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 3072

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
fail() {
  echo "$1" >&2
  vm 'for f in imago reverse-proxy; do echo "== $f"; tail -n 25 /var/log/ruix/$f.log; done; /sbin/ruix ctl status' >&2 || true
  exit 1
}
boot() {  # label
  qemu-system-x86_64 "${accel[@]}" -m 2048 -smp 2 \
    -netdev user,id=net0,restrict=on,hostfwd=tcp::2222-:22,hostfwd=tcp::8443-:443 -device e1000,netdev=net0 \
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
site=https://app.test:8443
web() { curl -sS --max-time 60 --resolve app.test:8443:127.0.0.1 --cacert "$work/ca.pem" "$@"; }
# A field of the JSON on standard input, as a Python expression of `d`.
json() { python3 -c 'import json, sys; d = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }
up() {
  for _ in $(seq 1 180); do web -f "$site/api/ping" 2>/dev/null | grep -q '"imago"' && return; sleep 1; done
  fail "imago does not answer through the proxy"
}
sign_in() {  # name password; prints the token
  web -f -H 'Content-Type: application/json' -d @- "$site/api/login" \
    <<<"{\"username\": \"$1\", \"password\": \"$2\"}" | json 'd["token"]'
}
as() { local token=$1; shift; web -f -H "Authorization: Bearer $token" "$@"; }
waits() {
  vm '/sbin/ruix ctl status' > "$work/status.txt"
  grep -q '^imago .*secret /run/secrets/imago/admin is missing' "$work/status.txt" \
    || fail "imago should wait for its password"
}
photos_of() {  # token number: Ann's timeline has so many
  for _ in $(seq 1 120); do
    [[ $(as "$1" "$site/api/timeline" | json 'sum(m["count"] for m in d)' 2>/dev/null) == "$2" ]] && return; sleep 1
  done
  fail "expected $2 photo(s): $(as "$1" "$site/api/timeline")"
}
server='for p in /proc/[0-9]*; do case "$(readlink $p/exe)" in */bin/imago-server) echo ${p#/proc/};; esac; done'

boot first
waits
echo "first boot: imago waits for its administrator's password"
tar -C "$photos" --owner=0 --group=0 -cf - older immich | vm 'tar -C /srv -xf -'
deploy
up
state=$(vm "pid=\$($server); grep -E '^(Uid|CapEff|CapBnd|NoNewPrivs|Seccomp):' /proc/\$pid/status
  for d in /var/lib/imago /srv/imago /run/imago; do echo \"directory \$(ls -lnd \$d)\"; done
  echo \"memory.max \$(cat /sys/fs/cgroup/services/imago/memory.max)\"
  echo \"memory.current \$(cat /sys/fs/cgroup/services/imago/memory.current)\"
  echo \"interfaces \$(tail -n +3 /proc/\$pid/net/dev | cut -d: -f1 | tr -d ' ' | tr '\\n' ' ')\"
  echo \"root \$(ls /proc/\$pid/root/srv | tr '\\n' ' ')\"")
echo "$state"
for expected in 'Uid:[[:space:]]*953[[:space:]]' 'CapEff:.*0000000000000000' 'CapBnd:.*0000000000000000' \
    'NoNewPrivs:.*1' 'Seccomp:.*2' 'drwx------.* 953 *953 .*/var/lib/imago' 'drwx------.* 953 *953 .*/srv/imago' \
    'memory.max 2147483648' '^root imago older $'; do
  grep -q "$expected" <<<"$state" || fail "expected '$expected'"
done
! sed -n 's/^interfaces //p' <<<"$state" | tr ' ' '\n' | grep -vxE 'lo|sit0|tunl0|ip6tnl0|gre0|ip_vti0|' | grep . \
  || fail "imago has a network"
echo "imago runs as uid 953 in its container, without a network"
! vm 'cat /proc/[0-9]*/cmdline 2>/dev/null | tr "\0" "\n"' | grep -qF "$admin_password" || fail "the password is an argument"

web -f "$site/" | grep -qi '<title>imago' || fail "no web interface"
[[ $(web -o /dev/null -w '%{http_code}' "$site/api/timeline") == 401 ]] || fail "the timeline without signing in"
echo "through the proxy: the web interface; the timeline needs a session"

admin=$(sign_in admin "$admin_password")
[[ $(as "$admin" "$site/api/timeline") == "[]" ]] || fail "photos on the first day"
as "$admin" -H 'Content-Type: application/json' -d "{\"name\": \"Ann\", \"password\": \"$ann_password\"}" "$site/api/users" >/dev/null
vm '/sbin/ruix ctl restart imago' | grep -q '^ok' || fail "restart"
up
ann=$(sign_in Ann "$ann_password")
photos_of "$ann" 1
echo "the library's photo is there, once its user is"

uploaded=$(as "$ann" -H 'Content-Type: application/octet-stream' --data-binary "@$photos/uploaded.jpg" "$site/api/assets?name=uploaded.jpg" | json 'd["id"]')
photos_of "$ann" 2
for _ in $(seq 1 60); do
  as "$ann" -o "$work/thumb" "$site/api/assets/$uploaded/thumb" 2>/dev/null && [[ -s "$work/thumb" ]] && break; sleep 1
done
file -b --mime-type "$work/thumb" | grep -q '^image/' || fail "no preview"
as "$ann" "$site/api/assets/$uploaded/original" | cmp - "$photos/uploaded.jpg" || fail "the original differs"
[[ $(web -o /dev/null -w '%{http_code}' "$site/api/assets/$uploaded/original") == 401 ]] || fail "an original without signing in"
[[ $(web -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $admin" "$site/api/assets/$uploaded/original") == 404 ]] \
  || fail "someone else sees Ann's photo"
vm 'find /srv/imago -name "*.jpg" -exec sha256sum {} +' | grep -q "$(sha256sum < "$photos/uploaded.jpg" | cut -d' ' -f1)" \
  || fail "the upload is not in /srv/imago"
echo "an upload over HTTPS: a preview, the same file, and nobody else sees it"

# As an administrator would, on the machine; its proxy has the test CA.
vm 'cat > /root/ca.pem; echo "127.0.0.1 app.test" >> /etc/hosts' < "$work/ca.pem"
import="IFS= read -r p; (umask 077; printf '%s' \"\$p\" > /root/ann.password); SSL_CERT_FILE=/root/ca.pem /sbin/imago-import --backup /srv/immich --imago https://app.test --user Ann --password-file /root/ann.password"
vm "$import --dry-run" <<<"$ann_password" 2>&1 | tee "$work/import.txt" | grep -q '^Of 1 photos and videos, 0 were here and 0 were copied' \
  || fail "dry run: $(cat "$work/import.txt")"
photos_of "$ann" 2
vm "$import" <<<"$ann_password" 2>&1 | tee "$work/import.txt" | grep -q '^Of 1 photos and videos, 0 were here and 1 were copied, with 1 albums' \
  || fail "import: $(cat "$work/import.txt")"
grep '^Of' "$work/import.txt"
vm "$import" <<<"$ann_password" 2>&1 | grep -q '1 were here and 0 were copied' || fail "a second import copies again"
photos_of "$ann" 3
as "$ann" "$site/api/albums" | json 'd[0]["name"], d[0]["count"]' | grep -qF "('Trip', 1)" || fail "no album"
echo "an Immich library came from its backup"

vm "kill -KILL \$($server)"
sleep 2
up
photos_of "$ann" 3
echo "after killing imago: steelman restarted it, and Ann is still signed in"
stop reboot
! grep -a -qF -e "$admin_password" "$image" || { echo "the administrator's password is on the disk" >&2; exit 1; }
boot second
waits
deploy
up
photos_of "$ann" 3
as "$ann" "$site/api/assets/$uploaded/original" | cmp - "$photos/uploaded.jpg" || fail "the original differs"
vm 'cat /srv/older/2019/older.jpg' | cmp - "$photos/older/2019/older.jpg" || fail "the library was changed"
echo "after a reboot: everything is there"
stop poweroff
echo "imago gate passed"

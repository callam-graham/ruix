#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 23 gate, WebAssembly services: a QEMU machine (the server kernel)
# serving hello-http, a WebAssembly component built from source by ruix's
# own WebAssembly toolchain (scheme/packages/hello-http.scm), with
# wasm-service-type: ruix-wasm runs it as its own account in a container
# with no network, granted one writable and one read-only directory and an
# environment variable, behind ruix-proxy. From this host, through the
# proxy (TLS 1.3, X25519MLKEM768), the component:
# - answers with its granted environment;
# - reads its read-only directory but not the machine's files, and cannot
#   write there; writes its writable directory (seen on the machine);
# - cannot open a TCP connection or send an HTTP request (none granted);
# - is stopped by its memory and time limits (500), and the next request is
#   served by a fresh instance.
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server, ruix-web-0.1.0, ruix-wasm-0.1.0
#                      and hello-http-0.1.0 (built or substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH). Needs curl with OpenSSL 3.5
# or newer and openssl.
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

# A test CA and the proxy's certificate for app.test.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 30 \
  -subj /CN=gate-ca -keyout "$work/ca.key" -out "$work/ca.pem" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=app.test \
  -keyout "$work/app.key" -out "$work/app.csr" 2>/dev/null
printf 'subjectAltName=DNS:app.test\n' > "$work/app.ext"
openssl x509 -req -in "$work/app.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" \
  -CAcreateserial -days 30 -extfile "$work/app.ext" -out "$work/app.pem" 2>/dev/null
# PEM lines joined with \n for printf in the machine's activation.
pem() { awk '{printf "%s\\\\n", $0}' "$1"; }

cat > "$work/os.scm" <<EOF
(import "channel:ruix/scheme/lib/linux-server.scm")
(import "channel:ruix/scheme/lib/image-tools.scm")
(import "channel:ruix/scheme/lib/ruix-web.scm")
(import "channel:ruix/scheme/lib/ruix-wasm.scm")
(import "channel:ruix/scheme/lib/hello-http.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/web.scm")
(import "channel:ruix/scheme/lib/services/wasm.scm")
(define bb (file-append "busybox-1.38.0" "/bin/busybox"))
;; The read-only directory's contents, and the proxy's certificate as
;; ruix-acme would have written it.
(define setup
  (simple-service "setup" activation-service-type
    (list (activation-program "static-files"
            (list bb "sh" "-c"
                  (string-append bb " mkdir -p /srv/hello && " bb " printf 'static-note\\\\n' > /srv/hello/note")))
          (activation-program "test-certificate"
            (list bb "sh" "-c"
                  (string-append
                   "B=" bb "; d=/var/lib/acme/certificates/web; \$B mkdir -p \$d && "
                   "\$B printf '$(pem "$work/app.pem")' > \$d/fullchain.pem && "
                   "\$B printf '$(pem "$work/app.key")' > \$d/privkey.pem && "
                   "\$B printf 'app.test\\\\n' > \$d/domains && "
                   "\$B chown -R acme:acme \$d && \$B chmod 750 \$d && \$B chmod 640 \$d/*"))))))
(define gate-definitions
  (declarations linux-server image-tools ruix-web ruix-wasm hello-http userland))
(operating-system
  (host-name "wasm")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions gate-definitions)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service openssh-service-type
                  (openssh-configuration "core-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         (service acme-service-type
                  (acme-configuration "" (list (acme-certificate "web" (list "app.test")))))
         setup
         (service wasm-service-type
                  (wasm-service-configuration "hello" 980
                    (file-append "hello-http-0.1.0" "/lib/wasm/hello_http.wasm")
                    (wasm-environment (list (list "GREETING" "gate")))
                    (wasm-directories (list "/var/lib/hello" "/data"))
                    (wasm-read-only-directories (list "/srv/hello" "/static"))
                    (wasm-memory-mib 64)
                    (wasm-timeout-seconds 3)))
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "app.test" (unix-backend "/run/hello" "http.sock"))))))))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)

"$ruix" image "$gen" --store "$store" --init "$init" --ruix "$machine_ruix" \
  --output "$image" --size-mib 2048

if [[ -e /dev/kvm ]]; then accel=(-enable-kvm -cpu host); else accel=(-accel tcg,thread=multi -cpu max); fi
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
          -o LogLevel=ERROR -o HostKeyAlgorithms=ssh-mldsa44-ed25519 -o KexAlgorithms=mlkem768x25519-sha256)
vm() { ssh -p 2222 -i "$work/clientkey" "${ssh_opts[@]}" root@127.0.0.1 "$@"; }
bb=/bin/busybox
qemu-system-x86_64 "${accel[@]}" -m 1024 \
  -netdev user,id=net0,hostfwd=tcp::2222-:22,hostfwd=tcp::8443-:443,hostfwd=tcp::8080-:80 \
  -device e1000,netdev=net0 -drive "file=$image,format=raw,if=ide,index=0" \
  -boot c -display none -serial "file:$work/serial.log" -monitor none -no-reboot &
qemu_pid=$!
for _ in $(seq 1 600); do vm true 2>/dev/null && break; sleep 1; done
vm true || { echo "no SSH" >&2; tail -n 30 "$work/serial.log" >&2; exit 1; }
until_vm() {  # seconds description command
  local limit=$1 what=$2; shift 2
  for _ in $(seq 1 "$limit"); do vm "$@" >/dev/null 2>&1 && return; sleep 1; done
  echo "timed out waiting for $what" >&2
  vm "$bb tail -n 20 /var/log/ruix/*.log; /sbin/ruix ctl status" >&2 || true
  exit 1
}
fail() { echo "$1" >&2; exit 1; }

until_vm 180 "the component and the proxy" "$bb test -S /run/hello/http.sock && $bb netstat -ltn | $bb grep -q ':443 '"
# Not this shell, whose own command line holds the pattern.
runner=$(vm 'for p in /proc/[0-9]*; do
    [ "$p" = /proc/$$ ] && continue
    /bin/busybox tr "\0" " " < $p/cmdline 2>/dev/null | /bin/busybox grep -q "/bin/ruix-wasm serve " \
      && /bin/busybox grep -E "^(Uid|CapEff|Seccomp|NSpid):" $p/status; done; true')
echo "$runner"
grep -q "Uid:[[:space:]]*980[[:space:]]" <<<"$runner" && grep -q "CapEff:[[:space:]]*0000000000000000" <<<"$runner" \
  && grep -q "Seccomp:[[:space:]]*2" <<<"$runner" && grep -qE "NSpid:[[:space:]]*[0-9]+[[:space:]]+2$" <<<"$runner" \
  || fail "ruix-wasm is not in its container as hello: $runner"
echo "ruix-wasm: uid 980, PID 2 of its container, no capabilities, seccomp"
app() {  # path
  curl -sS --resolve app.test:8443:127.0.0.1 --cacert "$work/ca.pem" -o "$work/body" -w '%{http_code}' \
    "https://app.test:8443$1"
}
expect() {  # path status body-pattern what
  local status; status=$(app "$1")
  [[ $status == "$2" ]] && grep -qE "$3" "$work/body" || fail "$4: $1 gave $status $(cat "$work/body")"
  echo "$4: $(head -c 120 "$work/body")"
}
curl -sS -v --resolve app.test:8443:127.0.0.1 --cacert "$work/ca.pem" -o /dev/null https://app.test:8443/ 2>"$work/curl.log"
grep -q X25519MLKEM768 "$work/curl.log" || fail "no post-quantum key exchange"
echo "proxy: $(grep -i 'SSL connection using' "$work/curl.log" | sed 's/^\* //')"
expect / 200 "^hello from wasm; GREETING=gate$" "environment"
expect "/read?/static/note" 200 "^read: static-note$" "read-only grant"
expect "/read?/etc/passwd" 200 "^error:" "the machine's files"
expect "/write?/static/x" 200 "^error:" "writing the read-only grant"
expect "/write?/data/x" 200 "^wrote$" "writable grant"
[[ $(vm "$bb cat /var/lib/hello/x") == written ]] || fail "the write did not reach /var/lib/hello"
echo "the write reached /var/lib/hello/x on the machine"
expect "/connect?10.0.2.2:22" 200 "^error:" "TCP without a grant"
expect "/fetch?http://10.0.2.2/" 200 "HttpRequestDenied" "HTTP without a grant"
status=$(app /grow); [[ $status == 500 ]] || fail "memory limit: $status"
echo "memory limit (64 MiB per instance): 500"
started=$(date +%s); status=$(app /spin); [[ $status == 500 ]] || fail "time limit: $status"
echo "time limit (3 s): 500 after $(( $(date +%s) - started ))s"
expect / 200 "^hello from wasm" "a fresh instance afterwards"
vm "/sbin/ruix ctl poweroff" >/dev/null 2>&1 || true
wait "$qemu_pid" || true
qemu_pid=
echo "Phase 23 WebAssembly gate passed"

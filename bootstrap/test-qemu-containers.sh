#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 22 gate, service containers and the reverse proxy: a QEMU machine
# (the server kernel, linux-6.12.121-server) whose services run as
# containers under steelman as PID 1 and root:
# - a probe container reports what it sees: PID 2 under its own PID 1,
#   its own host name, only a loopback interface, a root holding only its
#   store closure and declared paths, read-only, the seccomp filter, and
#   `unshare` refused;
# - a container over its memory limit is killed by the kernel
#   (memory.events), one forking past its task limit is held at it
#   (pids.events);
# - a Python HTTP server (glibc, dynamically linked) in a container with no
#   network listens on a Unix socket; its root holds exactly its closure;
# - the reverse proxy (ruix-proxy, in its own container with the machine's
#   network and only CAP_NET_BIND_SERVICE) serves it over TLS 1.3 to this
#   host's curl with X25519MLKEM768, refuses a classical-only client,
#   redirects HTTP to HTTPS, and reads its certificate (from a test CA made
#   here) as a member of the acme group;
# - the ACME client's container waits for its Cloudflare token secret,
#   which is never sent (it is tested against Pebble by
#   `RUIX_PEBBLE=... cargo test -p ruix-acme --test pebble`).
#
#   RUIX_SOURCE_STORE  a store holding the R2.12 system, the R6 image tools,
#                      linux-6.12.121-server (scheme/chains/linux-server.scm),
#                      python-3.13.18-gnu and ruix-web-0.1.0 (built or
#                      substituted)
#   RUIX_BWRAP         Bubblewrap, to run ruix's OpenSSH 10.6 on this host
#   RUIX_QEMU_IMAGE    output image path; must not exist
# Optional: RUIX_QEMU_INIT, RUIX_QEMU_RUIX (else built here; the static
# builds need x86_64-linux-musl-gcc on PATH). Needs curl with OpenSSL 3.5
# or newer (post-quantum key exchange) and openssl.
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
(import "channel:ruix/scheme/lib/python-build-system.scm")
(import "channel:ruix/scheme/lib/ruix-web.scm")
(import "channel:ruix/scheme/lib/services/openssh.scm")
(import "channel:ruix/scheme/lib/userland.scm")
(import "channel:ruix/scheme/lib/services/base.scm")
(import "channel:ruix/scheme/lib/services/web.scm")
(define bb (file-append "busybox-1.38.0" "/bin/busybox"))
(define (state name uid)
  (list (simple-service (string-append name "-account") account-service-type
          (list (user-group name uid) (user-account name uid name (string-append "/var/lib/" name))))
        (simple-service (string-append name "-state") activation-service-type
          (list (create-directory (string-append "/var/lib/" name) 493 (owner name) (group name))))))
;; Reports what a container sees, then waits.
(define probe
  (simple-service "probe" steelman-root-service-type
    (list (steelman-service "probe"
            (list bb "sh" "-c"
                  (string-append
                   "B=" bb "; r=/var/lib/probe/report; {"
                   " echo pid=\$\$ parent=\$PPID uid=\$(\$B id -u);"
                   " echo root=\$(\$B ls / | \$B tr '\\\\n' ' ');"
                   " echo store=\$(\$B ls /ruix/store | \$B wc -l);"
                   " echo host=\$(\$B cat /proc/sys/kernel/hostname);"
                   " echo interfaces=\$(\$B tail -n +3 /proc/net/dev | \$B cut -d: -f1 | \$B tr -d ' ');"
                   " \$B grep -E '^(Seccomp|NoNewPrivs|CapEff):' /proc/self/status;"
                   " if \$B unshare -U \$B true 2>/dev/null; then echo unshare-allowed; else echo unshare-refused; fi;"
                   " if \$B touch /ruix/x 2>/dev/null; then echo store-writable; fi;"
                   " if \$B test -e /var/lib/hog; then echo other-state-visible; fi;"
                   " echo done; } > \$r 2>&1; exec \$B sleep 100000"))
            (user "probe") (writable-paths "/var/lib/probe") (container)))))
;; Fills its /tmp (charged to its cgroup) past its memory limit.
(define hog
  (simple-service "hog" steelman-root-service-type
    (list (steelman-service "hog"
            (list bb "sh" "-c" (string-append bb " dd if=/dev/zero of=/tmp/fill bs=1M count=128; exec " bb " sleep 100000"))
            (user "hog") (writable-paths "/var/lib/hog") (respawn-limit 0)
            (container (memory-limit-mib 32))))))
;; Forks past its task limit.
(define forker
  (simple-service "forker" steelman-root-service-type
    (list (steelman-service "forker"
            (list bb "sh" "-c"
                  (string-append "B=" bb "; i=0; while [ \$i -lt 20 ]; do \$B sleep 100000 & i=\$((i+1)); done; wait"))
            (user "forker") (writable-paths "/var/lib/forker")
            (container (task-limit 8))))))
;; An HTTP server on a Unix socket, in a container without network.
(define hello-py
  "import http.server, socketserver, os
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        store = sorted(n.split('-', 1)[1] for n in os.listdir('/ruix/store'))
        body = ('hello from %s for %s; store: %s' % (open('/proc/sys/kernel/hostname').read().strip(), self.headers.get('X-Forwarded-For'), ' '.join(store))).encode()
        self.send_response(200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def address_string(self):
        return 'proxy'
class S(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    pass
path = '/run/hello/http.sock'
if os.path.exists(path):
    os.unlink(path)
server = S(path, H)
os.chmod(path, 0o666)
server.serve_forever()
")
(define hello
  (list (simple-service "hello" steelman-root-service-type
          (list (steelman-service "hello"
                  (list (file-append python-gnu "/bin/python3") "-c" hello-py)
                  (user "hello") (writable-paths "/run/hello") (container))))
        (simple-service "hello-account" account-service-type
          (list (user-group "hello" 970) (user-account "hello" 970 "hello" "/var/empty")))
        (simple-service "hello-socket" activation-service-type
          (list (create-directory "/run/hello" 493 (owner "hello") (group "hello"))))))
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
(define gate-definitions
  (declarations linux-server image-tools glibc-toolchain libraries python-3.13.18-gnu ruix-web userland))
(define gate-services
  (append
   (list (service dhcp-client-service-type (dhcp-client "eth0"))
         (service openssh-service-type
                  (openssh-configuration "core-profile"
                                         (ssh-authorized-keys "$(cat "$work/clientkey.pub")")))
         (service acme-service-type
                  (acme-configuration "" (list (acme-certificate "web" (list "app.test")))))
         test-certificate
         (service reverse-proxy-service-type
                  (reverse-proxy-configuration
                   (list (proxy-route "app.test" (unix-backend "/run/hello" "http.sock")))))
         probe hog forker)
   (state "probe" 971) (state "hog" 972) (state "forker" 973)
   hello))
(operating-system
  (host-name "containers")
  (kernel "linux-6.12.121-server")
  (initrd "busybox-1.38.0")
  (bootloader (syslinux-bootloader "image-tools-profile"))
  (packages (list "core-profile"))
  (definitions gate-definitions)
  (file-systems (list (file-system "/" "LABEL=RUIXROOT" "ext4")))
  (services gate-services))
EOF
export RUIX_CHANNEL_PATH="ruix=$PWD"
gen=$("$ruix" system build "$work/os.scm" --store "$store" | tail -n1)
"$ruix" system manifest "$gen" --store "$store" > "$work/manifest.json"
python3 - "$work/manifest.json" > "$work/hello-closure.txt" <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
for path in sorted(m["services"]["hello"]["container"]["store_paths"]):
    print(path.split("/")[-1].split("-", 1)[1])
PY
echo "hello's container closure: $(tr '\n' ' ' < "$work/hello-closure.txt")"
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

until_vm 120 "the probe's report" "$bb grep -q done /var/lib/probe/report"
report=$(vm "$bb cat /var/lib/probe/report")
echo "$report"
grep -q "^pid=2 parent=1 uid=971$" <<<"$report" || fail "probe: not PID 2 as its account"
grep -qE "^root=dev etc lib proc ruix tmp var ?$" <<<"$report" || fail "probe: unexpected root"
# Besides loopback, only the kernel's fallback tunnel devices (sit0 and
# the like, down), which every network namespace gets.
interfaces=$(sed -n 's/^interfaces=//p' <<<"$report")
grep -q "^host=probe$" <<<"$report" && grep -qw lo <<<"$interfaces" \
  && [[ -z $(tr ' ' '\n' <<<"$interfaces" | grep -vxE 'lo|sit0|tunl0|ip6tnl0|gre0|ip_vti0') ]] \
  || fail "probe: namespaces ($interfaces)"
grep -q "^Seccomp:[[:space:]]*2$" <<<"$report" && grep -q "^NoNewPrivs:[[:space:]]*1$" <<<"$report" \
  && grep -q "^CapEff:[[:space:]]*0000000000000000$" <<<"$report" || fail "probe: privileges"
grep -q "^unshare-refused$" <<<"$report" || fail "probe: unshare was allowed"
! grep -qE "store-writable|other-state-visible" <<<"$report" || fail "probe: saw too much"
store_count=$(sed -n 's/^store=//p' <<<"$report")
echo "probe: PID 2 as uid 971, host name probe, network devices: $interfaces, $store_count store path(s), seccomp, no capabilities, unshare refused"

until_vm 120 "hog's OOM kill" "$bb grep -q 'oom_kill [1-9]' /sys/fs/cgroup/services/hog/memory.events"
hog=$(vm "$bb cat /sys/fs/cgroup/services/hog/memory.max; $bb grep oom_kill /sys/fs/cgroup/services/hog/memory.events")
echo "hog: memory.max $(head -n1 <<<"$hog"), $(tail -n1 <<<"$hog")"
[[ $(head -n1 <<<"$hog") == 33554432 ]] || fail "hog: memory.max"
until_vm 60 "forker to reach its task limit" "$bb grep -q 'max [1-9]' /sys/fs/cgroup/services/forker/pids.events"
forker=$(vm "$bb cat /sys/fs/cgroup/services/forker/pids.max /sys/fs/cgroup/services/forker/pids.current")
[[ $(head -n1 <<<"$forker") == 8 && $(tail -n1 <<<"$forker") -le 8 ]] || fail "forker: $forker"
echo "forker: held at pids.max 8 ($(tail -n1 <<<"$forker") tasks)"

until_vm 120 "the proxy" "$bb test -S /run/hello/http.sock && $bb netstat -ltn | $bb grep -q ':443 '"
proxy=$(vm 'for p in /proc/[0-9]*; do
    /bin/busybox tr "\0" " " < $p/cmdline 2>/dev/null | /bin/busybox grep -q "^/ruix/store/[^ ]*/bin/ruix-proxy " \
      && /bin/busybox grep -E "^(Uid|Groups|CapEff|Seccomp):" $p/status; done; true')
echo "$proxy"
grep -q "Uid:[[:space:]]*960[[:space:]]" <<<"$proxy" && grep -q "CapEff:[[:space:]]*0000000000000400" <<<"$proxy" \
  && grep -q "Seccomp:[[:space:]]*2" <<<"$proxy" && grep -q "Groups:.*961" <<<"$proxy" \
  || fail "proxy: privileges: $proxy $(vm "$bb tail -n 20 /var/log/ruix/reverse-proxy.log")"
curl_app() { curl -sS --resolve app.test:8443:127.0.0.1 --cacert "$work/ca.pem" "$@" https://app.test:8443/page; }
response=$(curl_app -v 2>"$work/curl.log")
grep -q "X25519MLKEM768" "$work/curl.log" || fail "no post-quantum key exchange: $(grep -i 'SSL connection' "$work/curl.log")"
grep -q "^hello from hello for 10.0.2.2; store: " <<<"$response" || fail "proxy: $response"
echo "proxy: $(grep -i 'SSL connection using' "$work/curl.log" | sed 's/^\* //')"
echo "backend: ${response%%;*}"
served=$(sed 's/^.*store: //' <<<"$response" | tr ' ' '\n')
diff <(sort <<<"$served") <(sort "$work/hello-closure.txt") || fail "hello's root holds other store paths"
echo "hello's container holds exactly its closure ($(wc -l < "$work/hello-closure.txt") store paths)"
if curl_app --curves X25519 >/dev/null 2>&1; then fail "a classical-only client was served"; fi
echo "a classical-only client (X25519) is refused"
redirect=$(curl -sS -o /dev/null -w '%{http_code} %{redirect_url}' -H 'Host: app.test' http://127.0.0.1:8080/x)
[[ $redirect == "308 https://app.test/x" ]] || fail "redirect: $redirect"
echo "HTTP: 308 to https://app.test/x"
vm "/sbin/ruix ctl status" | tee "$work/status.txt" | grep -E "^(acme|hello|reverse-proxy|hog) "
grep -q "secret /run/secrets/acme/cloudflare-token is missing" "$work/status.txt" \
  || fail "acme: expected to wait for its token"
echo "acme: waits for its token secret"
vm "/sbin/ruix ctl poweroff" >/dev/null 2>&1 || true
wait "$qemu_pid" || true
qemu_pid=
echo "Phase 22 container gate passed"

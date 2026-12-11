#!/usr/bin/env bash
set -euo pipefail
if [[ $# -ne 0 ]]; then
  echo "usage: $0" >&2
  exit 2
fi
command -v unshare >/dev/null || { echo "unshare is required" >&2; exit 77; }
[[ -x target/debug/steelman ]] || { echo "build target/debug/steelman first" >&2; exit 2; }
tmp=$(mktemp -d)
pid=
cleanup() {
  if [[ -n "$pid" ]]; then
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT
export RUIX_PID1_TMP="$tmp"
python3 - "$tmp/manifest.json" <<'PY'
import json, sys
root = __import__('os').environ['RUIX_PID1_TMP']
def svc(command, requires=(), restart_limit=0):
    return {"command":["/bin/sh", "-c", command], "environment":{},
            "requires":list(requires), "user":"root", "group":"root",
            "restart_limit":restart_limit}
manifest = {
  "ir_version":1, "name":"pid1-demo", "packages":[], "accounts":{},
  "static_files":{}, "activation":[], "provenance":{},
  "services":{
    "base":svc("echo base-start >> \"$RUIX_PID1_TMP/order\"; trap 'echo base-stop >> \"$RUIX_PID1_TMP/order\"' TERM; while :; do sleep 1; done"),
    "app":svc("echo app-start >> \"$RUIX_PID1_TMP/order\"; trap 'echo app-stop >> \"$RUIX_PID1_TMP/order\"' TERM; while :; do sleep 1; done", ["base"]),
    "crash":svc("sleep 0.1; exit 1", restart_limit=2)
    ,"grandchild":svc("sleep 60 & child=$!; echo $child > \"$RUIX_PID1_TMP/grandchild.pid\"; wait $child")
  }
}
open(sys.argv[1], 'w').write(json.dumps(manifest))
PY
unshare -Urpf --mount-proc -- "$PWD/target/debug/steelman" "$tmp/manifest.json" \
  --socket "$tmp/ctl.sock" --logs "$tmp/logs" &
pid=$!
for _ in $(seq 1 100); do [[ -S "$tmp/ctl.sock" ]] && break; sleep 0.05; done
[[ -S "$tmp/ctl.sock" ]] || { echo "PID 1 control socket did not appear" >&2; exit 1; }
status() { target/debug/ruix ctl --socket "$tmp/ctl.sock" status; }
ctl() { target/debug/ruix ctl --socket "$tmp/ctl.sock" "$@"; }

grep -q '^base-start$' "$tmp/order"
grep -q '^app-start$' "$tmp/order"
[[ $(head -n 2 "$tmp/order" | tr '\n' ' ') == "base-start app-start " ]]
[[ -f "$tmp/logs/base.log" && -f "$tmp/logs/app.log" ]]
for _ in $(seq 1 100); do
  s=$(status)
  grep -q 'crash GaveUp restarts=2' <<<"$s" && break
  sleep 0.05
done
grep -q 'crash GaveUp restarts=2' <<<"$(status)"

for _ in $(seq 1 100); do [[ -s "$tmp/grandchild.pid" ]] && break; sleep 0.05; done
grandchild=$(cat "$tmp/grandchild.pid")
ctl stop grandchild >/dev/null
for _ in $(seq 1 100); do
  [[ ! -e "/proc/$grandchild" ]] && break
  sleep 0.05
done
[[ ! -e "/proc/$grandchild" ]] || { echo "service grandchild $grandchild survived stop" >&2; exit 1; }

ctl stop base >/dev/null
s=$(status)
grep -q 'base Stopped ' <<<"$s"
grep -q 'app Stopped ' <<<"$s"
ctl start base >/dev/null
s=$(status)
grep -q 'base Running ' <<<"$s"
grep -q 'app Running ' <<<"$s"
[[ $(tail -n 2 "$tmp/order" | tr '\n' ' ') == "base-start app-start " ]]

ns_init=$(cat "/proc/$pid/task/$pid/children")
[[ -n "$ns_init" ]] || { echo "cannot identify namespace PID 1" >&2; exit 1; }
kill -TERM "$ns_init"
# SIGTERM asks PID 1 to reboot (BusyBox's convention). In a PID namespace,
# reboot(2) ends the namespace's init as if by a signal: SIGHUP for a
# reboot (unshare reports 129), SIGINT for a power-off (130).
status=0
wait "$pid" || status=$?
pid=
[[ $status -eq 0 || $status -eq 129 || $status -eq 130 ]] || { echo "steelman exited with status $status" >&2; exit 1; }
[[ $(tail -n 2 "$tmp/order" | tr '\n' ' ') == "app-stop base-stop " ]]
echo "PID 1 namespace supervisor demonstration passed"

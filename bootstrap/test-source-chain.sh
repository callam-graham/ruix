#!/usr/bin/env bash
# Phase 7 gate check for a source-bootstrap chain entry point.
#
# Builds the chain twice in two fresh stores, requires identical output
# hashes, checks that the seed closure holds only fetched source archives,
# and optionally writes the `ruix seeds --json` and `--inventory --json`
# documents for the gate record.
#
#   bootstrap/test-source-chain.sh [scheme/chains/stage0.scm] [record-dir]
#
# With RUIX_REFERENCE_STORE=DIR, the chain is built once in a fresh store
# and compared with DIR, an existing store that already holds the chain's
# outputs (for long chains: R2 takes hours per build on two cores). Every
# output of the fresh build must exist in DIR with the same hash.
#
# Needs network access for the pinned sources, /usr/bin/bwrap, and a built
# target/debug/ruix. Exits 77 when a prerequisite is unavailable.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
entry=${1:-scheme/chains/stage0.scm}
record=${2:-}
ruix=${RUIX:-target/debug/ruix}
[[ -x "$ruix" ]] || { echo "build $ruix first (cargo build -p ruix-cli)" >&2; exit 77; }
[[ -x /usr/bin/bwrap ]] || { echo "/usr/bin/bwrap is required" >&2; exit 77; }
command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 77; }
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp" 2>/dev/null || true; rm -rf "$tmp"' EXIT

outputs() {
  python3 -I -c 'import sqlite3, sys
for path, digest in sqlite3.connect(sys.argv[1]).execute("SELECT path, hash FROM outputs ORDER BY path"):
    print(f"{path}|{digest}")' "$1/metadata.sqlite"
}
if [[ -n "${RUIX_REFERENCE_STORE:-}" ]]; then
  echo "== build a: $entry (reference: $RUIX_REFERENCE_STORE)"
  "$ruix" build "$entry" --store "$tmp/a"
  missing=$(join -t'|' -v1 <(outputs "$tmp/a") <(outputs "$RUIX_REFERENCE_STORE") | cut -d'|' -f1)
  if [[ -n "$missing" ]] || ! join -t'|' <(outputs "$tmp/a") <(outputs "$RUIX_REFERENCE_STORE") \
      | awk -F'|' '$2 != $3 { print "differs: " $1; bad = 1 } END { exit bad }'; then
    echo "FAIL: outputs differ from, or are absent in, the reference store: $missing" >&2
    exit 1
  fi
  echo "ok: $(outputs "$tmp/a" | wc -l) output(s) bit-identical to the reference store"
else
  for run in a b; do
    echo "== build $run: $entry"
    "$ruix" build "$entry" --store "$tmp/$run"
  done
  if ! diff <(outputs "$tmp/a") <(outputs "$tmp/b"); then
    echo "FAIL: output hashes differ between independent builds" >&2
    exit 1
  fi
  echo "ok: $(outputs "$tmp/a" | wc -l) output(s) bit-identical across two stores"
fi

"$ruix" seeds --json "$entry" --store "$tmp/a" > "$tmp/seeds.json"
"$ruix" seeds --inventory --json --store "$tmp/a" > "$tmp/inventory.json"
python3 - "$tmp/seeds.json" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1]))
bad = [s for s in doc["seeds"]
       if s["provenance"] != "fetched" or s["host_provided"]
       or not any(o["kind"] == "fetched" and o["content"] == "source" for o in s["origins"])]
if bad or doc["external_inputs"]:
    print("FAIL: closure is not purely fetched source:", bad, doc["external_inputs"], file=sys.stderr)
    sys.exit(1)
print(f"ok: seed closure is {len(doc['seeds'])} fetched source archive(s), no external inputs")
PY
if [[ -n "$record" ]]; then
  mkdir -p "$record"
  cp "$tmp/seeds.json" "$record/seeds.json"
  cp "$tmp/inventory.json" "$record/inventory.json"
  outputs "$tmp/a" > "$record/outputs.txt"
  echo "recorded gate documents in $record"
fi

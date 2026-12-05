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
# With RUIX_REFERENCE_OUTPUTS=FILE, the chain is built once and compared
# with a recorded outputs list (the `outputs.txt` of a gate record, written
# on another machine): every recorded output must be built with the same
# hash; outputs the record does not list are reported, not failed.
#
# With RUIX_KEEP_STORE=DIR, the single build of either reference mode uses
# DIR (new, or an existing store to build on) instead of a temporary store
# and keeps it (CI uploads it for the next stage).
#
# With RUIX_RECORD_ONLY=1, the chain is built once in a fresh store and not
# compared: the first half of a cross-run check, whose outputs.txt a later
# run verifies with RUIX_REFERENCE_OUTPUTS. Needs a record directory.
#
# RUIX selects the ruix binary and RUIX_BWRAP the bwrap (default
# /usr/bin/bwrap): R5 runs them as the source-built ruix and Bubblewrap.
#
# Needs network access for the pinned sources, bwrap, and a built
# target/debug/ruix. Exits 77 when a prerequisite is unavailable.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
entry=${1:-scheme/chains/stage0.scm}
record=${2:-}
ruix=${RUIX:-target/debug/ruix}
[[ -x "$ruix" ]] || { echo "build $ruix first (cargo build -p ruix-cli)" >&2; exit 77; }
bwrap=${RUIX_BWRAP:-/usr/bin/bwrap}
[[ -x "$bwrap" ]] || { echo "$bwrap is required" >&2; exit 77; }
command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 77; }
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp" 2>/dev/null || true; rm -rf "$tmp"' EXIT

outputs() {
  python3 -I -c 'import sqlite3, sys
for path, digest in sqlite3.connect(sys.argv[1]).execute("SELECT path, hash FROM outputs ORDER BY path"):
    print(f"{path}|{digest}")' "$1/metadata.sqlite"
}
store=$tmp/a
if [[ -n "${RUIX_KEEP_STORE:-}" ]]; then
  [[ -n "${RUIX_REFERENCE_STORE:-}${RUIX_REFERENCE_OUTPUTS:-}" ]] \
    || { echo "RUIX_KEEP_STORE needs a reference mode" >&2; exit 2; }
  store=$RUIX_KEEP_STORE
fi
if [[ -n "${RUIX_REFERENCE_STORE:-}" ]]; then
  echo "== build a: $entry (reference: $RUIX_REFERENCE_STORE)"
  "$ruix" build "$entry" --bwrap "$bwrap" --store "$store"
  missing=$(join -t'|' -v1 <(outputs "$store") <(outputs "$RUIX_REFERENCE_STORE") | cut -d'|' -f1)
  if [[ -n "$missing" ]] || ! join -t'|' <(outputs "$store") <(outputs "$RUIX_REFERENCE_STORE") \
      | awk -F'|' '$2 != $3 { print "differs: " $1; bad = 1 } END { exit bad }'; then
    echo "FAIL: outputs differ from, or are absent in, the reference store: $missing" >&2
    exit 1
  fi
  echo "ok: $(outputs "$store" | wc -l) output(s) bit-identical to the reference store"
elif [[ -n "${RUIX_RECORD_ONLY:-}" ]]; then
  [[ -n "$record" ]] || { echo "RUIX_RECORD_ONLY needs a record directory" >&2; exit 2; }
  echo "== build a: $entry (record only, not compared)"
  "$ruix" build "$entry" --bwrap "$bwrap" --store "$store"
  echo "ok: $(outputs "$store" | wc -l) output(s) recorded for a later comparison"
elif [[ -n "${RUIX_REFERENCE_OUTPUTS:-}" ]]; then
  echo "== build a: $entry (reference: $RUIX_REFERENCE_OUTPUTS)"
  "$ruix" build "$entry" --bwrap "$bwrap" --store "$store"
  outputs "$store" > "$tmp/built.txt"
  sort "$RUIX_REFERENCE_OUTPUTS" > "$tmp/recorded.txt"
  missing=$(join -t'|' -v2 "$tmp/built.txt" "$tmp/recorded.txt" | cut -d'|' -f1)
  if [[ -n "$missing" ]] || ! join -t'|' "$tmp/built.txt" "$tmp/recorded.txt" \
      | awk -F'|' '$2 != $3 { print "differs: " $1; bad = 1 } END { exit bad }'; then
    echo "FAIL: recorded outputs differ or were not built: $missing" >&2
    exit 1
  fi
  join -t'|' -v1 "$tmp/built.txt" "$tmp/recorded.txt" | cut -d'|' -f1 > "$tmp/extra.txt"
  # A reused store (RUIX_KEEP_STORE) may hold other chains' outputs too.
  head -n 20 "$tmp/extra.txt" | sed 's/^/not in the record: /'
  [[ $(wc -l < "$tmp/extra.txt") -le 20 ]] || echo "... $(wc -l < "$tmp/extra.txt") output(s) not in the record"
  echo "ok: $(wc -l < "$tmp/recorded.txt") recorded output(s) bit-identical"
else
  for run in a b; do
    echo "== build $run: $entry"
    "$ruix" build "$entry" --bwrap "$bwrap" --store "$tmp/$run"
  done
  if ! diff <(outputs "$tmp/a") <(outputs "$tmp/b"); then
    echo "FAIL: output hashes differ between independent builds" >&2
    exit 1
  fi
  echo "ok: $(outputs "$tmp/a" | wc -l) output(s) bit-identical across two stores"
fi

"$ruix" seeds --json "$entry" --store "$store" > "$tmp/seeds.json"
"$ruix" seeds --inventory --json --store "$store" > "$tmp/inventory.json"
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
  outputs "$store" > "$record/outputs.txt"
  echo "recorded gate documents in $record"
fi

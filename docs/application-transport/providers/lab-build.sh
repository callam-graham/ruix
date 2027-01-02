#!/usr/bin/env bash
set -euo pipefail
local_dir=$1
cargo test --locked --target x86_64-unknown-linux-musl --features rust --no-run --message-format=json-render-diagnostics |
    python3 -c 'import json,sys
paths = [x["executable"] for x in map(json.loads,sys.stdin) if x.get("executable") and x["profile"]["test"]]
assert len(paths)==1
print(paths[0])' > "$local_dir/path"
strip -o "$local_dir/probe" "$(cat "$local_dir/path")"

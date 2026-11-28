#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 2 ]]; then
  printf 'usage: %s URL SHA256\n' "$0" >&2
  exit 2
fi
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
mkdir -p "$cache_dir"
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$cache_dir/fetch-target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-store --bin ruix-fetch
CARGO_BUILD_JOBS=1 cargo build -p ruix-cli --bin ruix
fetcher="$cache_dir/fetch-target/x86_64-unknown-linux-gnu/release/ruix-fetch"
fetcher_hash=28afc09e454bcb9028bc7a6c4d3a3401149664640756845dcab09ce6157ed526
# The resolver configuration is a fetch input and part of the derivation
# identity, so it is pinned in the repository instead of copied from the host.
# RUIX_FETCH_RESOLV_CONF overrides it for networks that block public DNS; an
# override changes the fetch derivation ID.
resolver=${RUIX_FETCH_RESOLV_CONF:-bootstrap/fetch/resolv.conf}
resolver_hash=$(sha256sum "$resolver" | cut -d ' ' -f 1)
target/debug/ruix import-seed "$fetcher" "$fetcher_hash" fetcher --store "$store_dir"
target/debug/ruix import-seed "$resolver" "$resolver_hash" resolver --store "$store_dir"
module=$(mktemp)
trap 'rm -f "$module"' EXIT
python3 - "$module" "$fetcher_hash" "$resolver_hash" "$1" "$2" <<'PY'
import json, pathlib, sys
path, fetcher, resolver, url, digest = sys.argv[1:]
q = json.dumps
pathlib.Path(path).write_text(f'''(module
 (origin "fetcher" {q(fetcher)}) (origin "resolver" {q(resolver)})
 (fetch-source "download" "x86_64-unknown-linux-gnu" "fetcher" "resolver" {q(url)} {q(digest)})
 (root "download" "out"))\n''')
PY
target/debug/ruix build "$module" --store "$store_dir"

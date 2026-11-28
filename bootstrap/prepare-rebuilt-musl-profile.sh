#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-uutils-build.sh
bootstrap/prepare-musl-build.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-musl-loader" bb8a18021e9f1206c0450a786409ffbebe63f78411f9d33277a1d1606ddbee13 loader-selector --store "$store_dir"
profile=$("$ruix" build bootstrap/examples/rebuilt-musl-profile.scm --store "$store_dir" | tail -n 1)
printf '%s\n' "$profile"
closure_output=$("$ruix" closure "$profile" --store "$store_dir")
mapfile -t closure <<< "$closure_output"
bwrap_args=(--unshare-all --die-with-parent --dir /ruix --dir /ruix/store)
for logical in "${closure[@]}"; do
  bwrap_args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done
profile_backing="$store_dir${profile#/ruix}"
bwrap_args+=(--ro-bind "$profile_backing/bin" /bin --ro-bind "$profile_backing/lib" /lib)
bwrap "${bwrap_args[@]}" -- /bin/sh -c '/bin/echo hello-from-rebuilt-musl-profile'

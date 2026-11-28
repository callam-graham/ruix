#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-buildroot-demo.sh
bootstrap/prepare-linux-musl-sources.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-linux-headers" 31e5864e7d0a44b257e4115a1be2019adb4959be5c6a3a430ef2665e3a426316 linux-builder --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" build bootstrap/examples/linux-headers.scm --store "$store_dir"

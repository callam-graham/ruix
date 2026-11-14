#!/usr/bin/env bash
set -euo pipefail
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-buildroot-demo.sh
bootstrap/prepare-linux-musl-sources.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-linux-headers" 91e5d983849097d9e93f8bc482a0c351fe2d1af88cc594a839bb3337310a739e linux-builder --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" build bootstrap/examples/linux-headers.scm --store "$store_dir"

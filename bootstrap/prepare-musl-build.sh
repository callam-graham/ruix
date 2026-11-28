#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Requires the local Buildroot SDK and host make from the recorded environment.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-buildroot-demo.sh
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$cache_dir/helper-target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-source
ruix=target/debug/ruix
"$ruix" fetch-source https://musl.libc.org/releases/musl-1.2.5.tar.gz a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4 musl-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-musl-build" 6587d0b37ac393161cfa55059ad02f39944c31bdb4006a05e74c233464166719 musl-builder --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" build bootstrap/examples/musl.scm --store "$store_dir"

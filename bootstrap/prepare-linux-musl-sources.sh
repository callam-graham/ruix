#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$cache_dir/helper-target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-source
CARGO_BUILD_JOBS=1 cargo build -p ruix-cli --bin ruix
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-source" 5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3 unpacker --store "$store_dir"
"$ruix" fetch-source https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.73.tar.xz 4059d394cbf8e9548df36d37e0b8a80c4409ac4e14ecc5019a72a770ef7b41ba linux-source --store "$store_dir"
"$ruix" fetch-source https://musl.libc.org/releases/musl-1.2.5.tar.gz a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4 musl-source --store "$store_dir"
"$ruix" build bootstrap/examples/linux-musl-sources.scm --store "$store_dir"

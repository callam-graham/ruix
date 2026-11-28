#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Requires the verified vendor archive described in bootstrap/README.md.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
ruix=target/debug/ruix
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$cache_dir/helper-target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-source
CARGO_BUILD_JOBS=1 cargo build -p ruix-cli --bin ruix
"$ruix" import-seed "$helper_dir/ruix-source" 5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3 unpacker --store "$store_dir"
"$ruix" fetch-source https://static.crates.io/crates/coreutils/coreutils-0.12.0.crate a179dc3f3af0389cbd0a8d238ea047abbd72b47225bb49cbadb9a3824a44938e uutils-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/downloads/coreutils-0.12.0-vendor.tar.xz" d9221a204f5135748b0dcbd63ada4b76328c1283b826e675f73fd2724a97dac6 uutils-vendor --store "$store_dir"
"$ruix" build bootstrap/examples/uutils-sources.scm --store "$store_dir"

#!/usr/bin/env bash
# Build the demo-only setgroups shim (bootstrap/setgroups-shim.c) and import it
# as the `setgroups-shim` seed. CC must target the image's libc (the musl
# toolchain), for example the Buildroot SDK's x86_64-linux-gcc.
#   usage: bootstrap/build-setgroups-shim.sh STORE_DIR
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -ne 1 ]]; then
  echo "usage: $0 STORE_DIR" >&2
  exit 2
fi
store_dir=$1
cc=${CC:?set CC to a compiler targeting the image libc (musl)}
out_dir=$(mktemp -d)
trap 'rm -rf "$out_dir"' EXIT
"$cc" -shared -fPIC -O2 -Wall -Werror -o "$out_dir/setgroups-shim.so" bootstrap/setgroups-shim.c
hash=$(sha256sum "$out_dir/setgroups-shim.so" | cut -d ' ' -f 1)
cargo build -p ruix-cli --bin ruix
target/debug/ruix import-seed "$out_dir/setgroups-shim.so" "$hash" setgroups-shim --store "$store_dir"

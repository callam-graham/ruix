#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
pkg_dir="$cache_dir/alpine-elf-packages"
mkdir -p "$pkg_dir"
tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT
while read -r package digest; do
  if [[ ! -f "$pkg_dir/$package" ]]; then
    curl -fL "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/$package" -o "$pkg_dir/$package"
  fi
  printf '%s  %s\n' "$digest" "$pkg_dir/$package" | sha256sum -c -
  tar -xzf "$pkg_dir/$package" --warning=no-unknown-keyword -C "$tmp_dir" 2>/dev/null
done <<'PACKAGES'
elfutils-dev-0.191-r0.apk 3cc8f8988121a0c632b2112a23752599bec0346c92cfd3deb0422adc229f7636
libelf-0.191-r0.apk 6f98ef2df0544da22d910bc93fdb8eb50654ac822dd9d25f3a39ba8acde6c649
zlib-1.4-r0.apk a88ff332b239e7efa688a04832da72687fe3701a952b92c9422b3dc985a3c220
zstd-libs-1.5.6-r2.apk 45a06bfc107f44502b7e0503fcd5c8d2d2e6cff255134ed959275eb99caf9979
libcrypto3-3.3.7-r2.apk 3c6fb1c90a974ef0fc83687868712340ca3df3ef5206cfc79fd81ff16f22596a
openssl-dev-3.3.7-r2.apk 13c281172385114cc46661dba5225fe4d872ea2bce6e68e3a45d7040294b6265
PACKAGES
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$tmp_dir" -cf "$cache_dir/alpine-libelf.tar" usr/include/libelf.h usr/include/gelf.h usr/include/openssl usr/lib/libelf.so usr/lib/libelf.so.1 usr/lib/libelf-0.191.so usr/lib/libz.so.1 usr/lib/libz.so.1.4 usr/lib/libzstd.so.1 usr/lib/libzstd.so.1.5.6 usr/lib/libcrypto.so usr/lib/libcrypto.so.3

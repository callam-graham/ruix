#!/usr/bin/env bash
set -euo pipefail
# Reproduces only on the recorded host and with the verified local vendor bundle.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
ruix=target/debug/ruix
bootstrap/prepare-buildroot-demo.sh
bootstrap/prepare-uutils-sources.sh
mkdir -p "$cache_dir/gnu-link-seed"
for name in Scrt1.o crti.o crtn.o libutil.a librt.a libpthread.a libdl.a; do
  cp -pL "/usr/lib/x86_64-linux-gnu/$name" "$cache_dir/gnu-link-seed/$name"
done
for name in crtbeginS.o crtendS.o; do
  cp -pL "/usr/lib/gcc/x86_64-linux-gnu/14/$name" "$cache_dir/gnu-link-seed/$name"
done
cp -pL /lib/x86_64-linux-gnu/libc.so.6 "$cache_dir/gnu-link-seed/libc.so"
cp -pL /lib/x86_64-linux-gnu/libm.so.6 "$cache_dir/gnu-link-seed/libm.so"
cp -pL /lib/x86_64-linux-gnu/libgcc_s.so.1 "$cache_dir/gnu-link-seed/libgcc_s.so"
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$cache_dir/gnu-link-seed" -cf "$cache_dir/gnu-link-seed.tar" .
"$ruix" import-seed "$cache_dir/gnu-link-seed.tar" aad533e8f7d2be9f8e1abaf4583849d0e46ae4898601defa72338d942471fd5f gnu-link-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-rustc-wrapper" 2ae80db02c9b554b8d5b4f85e4a4badc97a28bc7af72b2c7e9ce6da0a150b9e2 rustc-wrapper --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-cargo-uutils" 6c6180052065b11080f72dec18ae524142f179cb07f6a32e33912cf9bbf70e13 cargo-helper --store "$store_dir"
profile=$("$ruix" build bootstrap/examples/uutils-profile.scm --store "$store_dir" | tail -n 1)
printf '%s\n' "$profile"
closure_output=$("$ruix" closure "$profile" --store "$store_dir")
mapfile -t closure <<< "$closure_output"
bwrap_args=(--unshare-all --die-with-parent --dir /ruix --dir /ruix/store)
for logical in "${closure[@]}"; do
  bwrap_args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done
profile_backing="$store_dir${profile#/ruix}"
bwrap_args+=(--ro-bind "$profile_backing/bin" /bin --ro-bind "$profile_backing/lib" /lib)
bwrap "${bwrap_args[@]}" -- /bin/sh -c '/bin/echo hello-from-uutils-profile'

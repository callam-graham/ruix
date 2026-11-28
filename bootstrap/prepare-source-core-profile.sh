#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-rebuilt-musl-profile.sh
ruix=target/debug/ruix
mkdir -p "$cache_dir/bzip-tool/bin" "$cache_dir/gnu-bzip-libs"
cp -L /usr/bin/bzip2 "$cache_dir/bzip-tool/bin/bzip2"
for lib in libdl.so.2 librt.so.1 libpthread.so.0 libc.so.6 libgcc_s.so.1 libm.so.6 libz.so.1 libbz2.so.1.0; do
  cp -L "/lib/x86_64-linux-gnu/$lib" "$cache_dir/gnu-bzip-libs/$lib"
done
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$cache_dir/bzip-tool" -cf "$cache_dir/bzip-tool.tar" .
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$cache_dir/gnu-bzip-libs" -cf "$cache_dir/gnu-bzip-libs.tar" .
"$ruix" fetch-source https://busybox.net/downloads/busybox-1.37.0.tar.bz2 3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4 busybox-source --store "$store_dir"
"$ruix" import-seed bootstrap/busybox/ruix.config 57c2b2c003f8457d977fb145f0d5867383e0bda11180670ff59ee0a9ab13c14a busybox-config --store "$store_dir"
"$ruix" import-seed "$cache_dir/bzip-tool.tar" 73c91e1c22b53ac6923ed29bb7b8b0fcde315bb7c69634e51e6ec6efd3f53351 bzip-tool-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-bzip-libs.tar" abe8e5b96cffbd4d941a05eba35c4f08eca2bba69b879618ffa4679ce2ae3acd bzip-libs-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-busybox-build" 3cb37458215d67997208057ad42518aec8406fff4fa8e8d0f3c0e685f48c059c busybox-builder --store "$store_dir"
profile=$("$ruix" build bootstrap/examples/source-core-profile.scm --store "$store_dir" | tail -n 1)
printf '%s\n' "$profile"
closure_output=$("$ruix" closure "$profile" --store "$store_dir")
mapfile -t closure <<< "$closure_output"
bwrap_args=(--unshare-all --die-with-parent --dir /ruix --dir /ruix/store)
for logical in "${closure[@]}"; do
  bwrap_args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done
profile_backing="$store_dir${profile#/ruix}"
bwrap_args+=(--ro-bind "$profile_backing/bin" /bin --ro-bind "$profile_backing/lib" /lib)
bwrap "${bwrap_args[@]}" -- /bin/sh -c '/bin/echo hello-from-source-profile; /bin/ip link show lo'

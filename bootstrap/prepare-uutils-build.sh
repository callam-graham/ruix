#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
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
"$ruix" import-seed "$cache_dir/gnu-link-seed.tar" b41654c5e692275abd6f5b5e2b08f1ca182239a596256343ae99850b21919d27 gnu-link-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-rustc-wrapper" 46a9757e8a13a0f1f41ee579e636a19d6bf999bba35644213fa1b29820815b2f rustc-wrapper --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-cargo-uutils" c43688be6b3dc24b7676b83425d3d1248ad4caba70e31f21bb9c8dc9d1ef3308 cargo-helper --store "$store_dir"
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

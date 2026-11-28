#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
ruix=target/debug/ruix
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-src.tar.xz be1816e7f6c40abb90245ad6e024bed2a7e88d7dda4561e4d5470207df616b9f rust-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-x86_64-unknown-linux-gnu.tar.xz e974f036b28565f37c0f3bd92ddefa809bee16c04f9dcf07b9ed96e05aaaf7c4 rustc-seed --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/cargo-1.98.1-x86_64-unknown-linux-gnu.tar.xz ea1de9f9e23107d97ee2b41a72c552f34064a593da503789218387aee59f3ba4 cargo-seed --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-gnu.tar.xz fa3ff450172a16c026944030230c5069947af93c728d9179971d44e5e0cfb561 host-std-seed --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-musl.tar.xz bd9f35880de21dab0e387e84009c00001ae7836a4ba565cb16823f13f75f325f musl-std-seed --store "$store_dir"
"$ruix" fetch-source 'https://github.com/astral-sh/python-build-standalone/releases/download/20251014/cpython-3.13.9+20251014-x86_64-unknown-linux-gnu-install_only.tar.gz' b4b0204658930337c85c321b49ed2585fe544097a72bc76dcf0b77e49fff8473 python-runtime --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/lib/libc.so" 54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440 musl-loader --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0 gnu-loader --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
runtime_dir="$cache_dir/gnu-runtime-rust"
printf '%s  %s\n' e3981d10efd152a53f083e38f5f9ddde7a049c85d0ab388a5eec91b52fc98a11 /lib/x86_64-linux-gnu/libutil.so.1 | sha256sum -c -
mkdir -p "$runtime_dir"
find "$runtime_dir" -mindepth 1 -maxdepth 1 -delete
for lib in libdl.so.2 librt.so.1 libpthread.so.0 libc.so.6 libgcc_s.so.1 libm.so.6 libz.so.1 libutil.so.1; do
  cp -L "/lib/x86_64-linux-gnu/$lib" "$runtime_dir/"
done
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$runtime_dir" -cf "$cache_dir/gnu-runtime-rust.tar" .
printf '%s  %s\n' e36b71ffa8f818aaf1169a867b70904c43a2b3f94f816a55f4a3c8e359d6b36e "$cache_dir/gnu-runtime-rust.tar" | sha256sum -c -
"$ruix" import-seed "$cache_dir/gnu-runtime-rust.tar" e36b71ffa8f818aaf1169a867b70904c43a2b3f94f816a55f4a3c8e359d6b36e gnu-rust-libs-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/bin/busybox" b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d busybox --store "$store_dir"
"$ruix" build scheme/packages/rust.scm --store "$store_dir"

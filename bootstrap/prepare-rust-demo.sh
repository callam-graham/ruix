#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Run from the repository root on the recorded x86-64 GNU development host.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_target="$cache_dir/helper-target"
mkdir -p "$cache_dir/gnu-runtime"
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$helper_target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-source
CARGO_BUILD_JOBS=1 cargo build -p ruix-cli --bin ruix
helper_dir="$helper_target/x86_64-unknown-linux-gnu/release"
for lib in libdl.so.2 librt.so.1 libpthread.so.0 libc.so.6 libgcc_s.so.1 libm.so.6 libz.so.1; do
  cp -L "/lib/x86_64-linux-gnu/$lib" "$cache_dir/gnu-runtime/"
done
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$cache_dir/gnu-runtime" -cf "$cache_dir/gnu-runtime.tar" .
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-source" 5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3 unpacker --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-run" 2312da3b61868aca111d8d8cbd29cf497edec0cd1a5440825173d6d18a53c42e runner --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-sysroot" cabd8f6d9295ed02c56f817d180095c0b8100643a2d02a820e2ed8a3230b61c5 sysroot-helper --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-runtime.tar" 2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c gnu-libs-source --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0 gnu-loader --store "$store_dir"
"$ruix" import-seed bootstrap/examples/hello.rs d06e1738c3d54ea186fc9361925b1ec146abb546f9655a617407788b6ac7dee1 hello-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-x86_64-unknown-linux-gnu.tar.xz e974f036b28565f37c0f3bd92ddefa809bee16c04f9dcf07b9ed96e05aaaf7c4 rustc-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-gnu.tar.xz fa3ff450172a16c026944030230c5069947af93c728d9179971d44e5e0cfb561 hoststd-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-musl.tar.xz bd9f35880de21dab0e387e84009c00001ae7836a4ba565cb16823f13f75f325f targetstd-source --store "$store_dir"
"$ruix" build bootstrap/examples/rust-hello.scm --store "$store_dir"

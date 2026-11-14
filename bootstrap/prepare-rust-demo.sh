#!/usr/bin/env bash
set -euo pipefail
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
"$ruix" import-seed "$helper_dir/ruix-source" 917aa065380a1e0893485fdeef4bbf7dbe7dce08a9a6a5cef901607a68a5bf97 unpacker --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-run" 0e96f8f7c23ee012d6f175deb9ee40336d99e86b5dcf14419bf09bd733613041 runner --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-sysroot" 5f2a076d5e6735bcdeb58898fc5195d2f5fe6854fe3493055051859d5547bb06 sysroot-helper --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-runtime.tar" 67b72fbe9ae073231fa3769bf6bb9c163e55ebf7efc108438e1421e3dd21ec44 gnu-libs-source --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 c8438e4fde1934e61c88311633f00949ff645d5c04cdb8671fa3d78164d2f307 gnu-loader --store "$store_dir"
"$ruix" import-seed bootstrap/examples/hello.rs d06e1738c3d54ea186fc9361925b1ec146abb546f9655a617407788b6ac7dee1 hello-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rustc-1.98.1-x86_64-unknown-linux-gnu.tar.xz e974f036b28565f37c0f3bd92ddefa809bee16c04f9dcf07b9ed96e05aaaf7c4 rustc-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-gnu.tar.xz fa3ff450172a16c026944030230c5069947af93c728d9179971d44e5e0cfb561 hoststd-source --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/rust-std-1.98.1-x86_64-unknown-linux-musl.tar.xz bd9f35880de21dab0e387e84009c00001ae7836a4ba565cb16823f13f75f325f targetstd-source --store "$store_dir"
"$ruix" build bootstrap/examples/rust-hello.scm --store "$store_dir"

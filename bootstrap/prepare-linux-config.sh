#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# These pinned Debian packages are bootstrap inputs, not target packages.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
tools_dir="$cache_dir/tools"
bison="$tools_dir/bison_2%3a3.8.2+dfsg-1+b2_amd64.deb"
flex="$tools_dir/flex_2.6.4-8.2+b4_amd64.deb"
printf '%s  %s\n' ce6eb1f7aad18850e32d223a68f54bcbe756d74f138c8ec5460ad9d220f4d335 "$bison" 75f963765232c356d0a2fb70e780dfa9de2425aca036ec60eefb7fc98a2c905b "$flex" | sha256sum -c -
tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT
dpkg-deb -x "$bison" "$tmp_dir"
dpkg-deb -x "$flex" "$tmp_dir"
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$tmp_dir/usr" -cf "$cache_dir/kernel-host-tools.tar" bin/bison bin/flex share/bison
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$cache_dir/helper-target" RUSTFLAGS='-C target-feature=+crt-static' \
  cargo build --release --target x86_64-unknown-linux-gnu -p ruix-source
CARGO_BUILD_JOBS=1 cargo build -p ruix-cli --bin ruix
mkdir -p "$cache_dir/gnu-runtime"
for lib in libdl.so.2 librt.so.1 libpthread.so.0 libc.so.6 libgcc_s.so.1 libm.so.6 libz.so.1; do
  cp -L "/lib/x86_64-linux-gnu/$lib" "$cache_dir/gnu-runtime/"
done
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$cache_dir/gnu-runtime" -cf "$cache_dir/gnu-runtime.tar" .
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-source" 5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3 unpacker --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-runtime.tar" 2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c gnu-libs-source --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0 gnu-loader --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/images/x86_64-buildroot-linux-musl_sdk-buildroot.tar.gz" d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406 buildroot-sdk --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/bin/busybox" b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d busybox --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/lib/libc.so" 54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440 musl-loader --store "$store_dir"
"$ruix" fetch-source https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.73.tar.xz 4059d394cbf8e9548df36d37e0b8a80c4409ac4e14ecc5019a72a770ef7b41ba linux-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-linux-config" c9f4f9315fd97fc1ebd9c8ac88cab454d624b368e74323fc5792a964ffee6fed linux-config-builder --store "$store_dir"
"$ruix" import-seed "$cache_dir/kernel-host-tools.tar" e57e699af69e8a4830f7a2437a8d23a539a6a0844e83381455d251cc82f40aea kernel-host-tools --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" build bootstrap/examples/linux-config.scm --store "$store_dir"

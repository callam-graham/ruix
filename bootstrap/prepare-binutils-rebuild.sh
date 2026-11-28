#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
ruix=target/debug/ruix
"$ruix" import-seed "$cache_dir/output/images/x86_64-buildroot-linux-musl_sdk-buildroot.tar.gz" d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406 buildroot-sdk --store "$store_dir"
"$ruix" import-seed "$cache_dir/buildroot-2025.02.12/dl/binutils/binutils-2.43.1.tar.xz" 13f74202a3c4c51118b797a39ea4200d3f6cfbe224da6d1d95bb938480132dfd binutils-source --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-runtime.tar" 2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c gnu-libs-source --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0 gnu-loader --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/bin/busybox" b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d busybox --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/lib/libc.so" 54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440 musl-loader --store "$store_dir"
"$ruix" build scheme/packages/binutils.scm --store "$store_dir"

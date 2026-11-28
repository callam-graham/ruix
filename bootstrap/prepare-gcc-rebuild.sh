#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
ruix=target/debug/ruix
"$ruix" import-seed "$cache_dir/output/images/x86_64-buildroot-linux-musl_sdk-buildroot.tar.gz" d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406 buildroot-sdk --store "$store_dir"
"$ruix" import-seed "$cache_dir/buildroot-2025.02.12/dl/gcc/gcc-13.4.0.tar.xz" 9c4ce6dbb040568fdc545588ac03c5cbc95a8dbf0c7aa490170843afb59ca8f5 gcc-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/buildroot-2025.02.12/dl/gmp/gmp-6.3.0.tar.xz" a3c2b80201b89e68616f4ad30bc66aee4927c3ce50e33929ca819d5c43538898 gmp-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/buildroot-2025.02.12/dl/mpfr/mpfr-4.1.1.tar.xz" ffd195bd567dbaffc3b98b23fd00aad0537680c9896171e44fe3ff79e28ac33d mpfr-source --store "$store_dir"
"$ruix" import-seed "$cache_dir/buildroot-2025.02.12/dl/mpc/mpc-1.3.1.tar.gz" ab642492f5cf882b74aa0cb730cd410a81edcdbec895183ce930e706c1c759b8 mpc-source --store "$store_dir"
"$ruix" import-seed /usr/bin/make 8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7 host-make --store "$store_dir"
"$ruix" import-seed "$cache_dir/gnu-runtime.tar" 2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c gnu-libs-source --store "$store_dir"
"$ruix" import-seed /lib64/ld-linux-x86-64.so.2 438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0 gnu-loader --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/bin/busybox" b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d busybox --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/lib/libc.so" 54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440 musl-loader --store "$store_dir"
"$ruix" import-seed /usr/bin/mawk eff9f2b711eb5bee1b58d4d33b891e8da8f6534655d3854a45bd10217dbb28e6 mawk --store "$store_dir"
"$ruix" build scheme/packages/gcc.scm --store "$store_dir"

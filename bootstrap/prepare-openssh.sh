#!/usr/bin/env bash
set -euo pipefail
# Experimental OpenSSH build: --without-openssl has upstream's limited crypto.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-musl-build.sh
ruix=target/debug/ruix
"$ruix" fetch-source https://sources.buildroot.net/libzlib/zlib-1.3.2.tar.xz d7a0654783a4da529d1bb793b7ad9c3318020af77667bcae35f95d0e42a792f3 zlib-source --store "$store_dir"
"$ruix" fetch-source https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-9.9p2.tar.gz 91aadb603e08cc285eddf965e1199d02585fa94d994d6cae5b41e1721e215673 openssh-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-zlib-build" e14cf4a02beb413388c276e85ddbd517b9131c69569f460296ef2d0f4d8a4261 zlib-builder --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-openssh-build" 04a55a40647410f1a35e1159d524ef119404beb645fc8cac23279441b725acec openssh-builder --store "$store_dir"
"$ruix" build bootstrap/examples/openssh.scm --store "$store_dir"

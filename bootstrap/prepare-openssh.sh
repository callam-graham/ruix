#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Experimental OpenSSH build: --without-openssl has upstream's limited crypto.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-musl-build.sh
ruix=target/debug/ruix
"$ruix" fetch-source https://sources.buildroot.net/libzlib/zlib-1.3.2.tar.xz d7a0654783a4da529d1bb793b7ad9c3318020af77667bcae35f95d0e42a792f3 zlib-source --store "$store_dir"
"$ruix" fetch-source https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-9.9p2.tar.gz 91aadb603e08cc285eddf965e1199d02585fa94d994d6cae5b41e1721e215673 openssh-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-zlib-build" 58bc72356cd05ce58d7ad5861d8852710cd7b9168cd27a4fcb2c2fb543ea404e zlib-builder --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-openssh-build" ee15342f16c387f59307bd44fde2972d14e40d6e4c6d3d88ea1d7c2de2ec5e57 openssh-builder --store "$store_dir"
"$ruix" build bootstrap/examples/openssh.scm --store "$store_dir"

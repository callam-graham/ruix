#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-elf-seed.sh
bootstrap/prepare-openssh.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-openssh-ssl-build" 002698f9cdb990e03ae69eb01b7dccb515348f4baa09f6c399c7cf991941436f openssh-builder --store "$store_dir"
"$ruix" import-seed "$cache_dir/alpine-libelf.tar" 4b2fad8596a6f6f7350952be0fb468d11fd88826bcb76feef96429a93d141a1b ssl-tools --store "$store_dir"
"$ruix" build bootstrap/examples/openssh-ssl.scm --store "$store_dir"

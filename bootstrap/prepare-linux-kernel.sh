#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-elf-seed.sh
bootstrap/prepare-perl-seed.sh
bootstrap/prepare-linux-config.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-linux-build" d167092e59a63588ac4ca427a2d37713071118ca97696a51d560cd16954f7df8 kernel-builder --store "$store_dir"
"$ruix" import-seed "$cache_dir/alpine-libelf.tar" 4b2fad8596a6f6f7350952be0fb468d11fd88826bcb76feef96429a93d141a1b elf-tools --store "$store_dir"
"$ruix" import-seed "$cache_dir/perl-seed.tar" 338d444324aba7ecf946cdc4cc46fd6b74afe0966284cadb4dbba63bab4eda79 perl-source --store "$store_dir"
"$ruix" build bootstrap/examples/linux-kernel.scm --store "$store_dir"

#!/usr/bin/env bash
set -euo pipefail
# Recorded Debian perl-base 5.40.1-6 and libcrypt1 1:4.4.38-1 host runtime.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
mkdir -p "$cache_dir"
tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT
mkdir -p "$tmp_dir/bin" "$tmp_dir/lib" "$tmp_dir/share" "$tmp_dir/arch"
cp -L /usr/bin/perl "$tmp_dir/bin/perl"
cp -L /lib/x86_64-linux-gnu/libcrypt.so.1 "$tmp_dir/lib/libcrypt.so.1"
cp -a /usr/share/perl/5.40.1/. "$tmp_dir/share/"
cp -a /usr/lib/x86_64-linux-gnu/perl/5.40.1/. "$tmp_dir/arch/"
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$tmp_dir" -cf "$cache_dir/perl-seed.tar" .
printf '%s  %s\n' 0ef7991928359d22a404ec159ea383a1d4c11448a17f33a2c2e928c889d257e5 "$cache_dir/perl-seed.tar" | sha256sum -c -

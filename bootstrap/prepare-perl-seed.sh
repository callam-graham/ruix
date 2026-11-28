#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Recorded Debian perl-base 5.40.1-6 and libcrypt1 1:4.4.38-1 host runtime.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
mkdir -p "$cache_dir"
tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT
mkdir -p "$tmp_dir/bin" "$tmp_dir/lib" "$tmp_dir/share" "$tmp_dir/arch"
# Locate perl, its library directories and libcrypt from the host perl itself
# instead of assuming Debian paths. The pinned hash below only matches the
# recorded Debian runtime; other hosts fail the check explicitly.
perl=$(command -v perl) || { echo "perl is required on the host" >&2; exit 1; }
privlib=$("$perl" -MConfig -e 'print $Config{privlibexp}')
archlib=$("$perl" -MConfig -e 'print $Config{archlibexp}')
libcrypt=$(ldd "$perl" | awk '$1 == "libcrypt.so.1" { print $3 }')
[[ -n "$libcrypt" && -r "$libcrypt" ]] || { echo "cannot find libcrypt.so.1 for $perl" >&2; exit 1; }
cp -L "$perl" "$tmp_dir/bin/perl"
cp -L "$libcrypt" "$tmp_dir/lib/libcrypt.so.1"
cp -a "$privlib/." "$tmp_dir/share/"
cp -a "$archlib/." "$tmp_dir/arch/"
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C "$tmp_dir" -cf "$cache_dir/perl-seed.tar" .
expected=338d444324aba7ecf946cdc4cc46fd6b74afe0966284cadb4dbba63bab4eda79
if ! printf '%s  %s\n' "$expected" "$cache_dir/perl-seed.tar" | sha256sum -c --quiet -; then
  echo "perl seed does not match the recorded Debian perl-base 5.40.1-6 runtime;" >&2
  echo "this host ($perl, $privlib, $archlib) needs a newly recorded pin" >&2
  exit 1
fi

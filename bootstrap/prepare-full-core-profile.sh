#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
bootstrap/prepare-source-core-profile.sh
bootstrap/prepare-openssh-ssl.sh
ruix=target/debug/ruix
"$ruix" import-seed "$helper_dir/ruix-profile-tree" a37aee44c5ec3ed64c855fe0255a5b0fa9eb7742f7163a74287a6858ac4b93fc profile-helper --store "$store_dir"
profile=$("$ruix" build bootstrap/examples/full-core-profile.scm --store "$store_dir" | tail -n 1)
printf '%s\n' "$profile"
closure_output=$("$ruix" closure "$profile" --store "$store_dir")
mapfile -t closure <<< "$closure_output"
tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT
printf 'root:x:0:0:root:/root:/bin/sh\n' > "$tmp_dir/passwd"
args=(--unshare-all --uid 0 --gid 0 --die-with-parent --dev /dev --dir /ruix --dir /ruix/store)
for logical in "${closure[@]}"; do
  args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done
backing="$store_dir${profile#/ruix}"
args+=(--ro-bind "$backing/bin" /bin --ro-bind "$backing/lib" /lib --dir /usr --ro-bind "$backing/sbin" /usr/sbin --ro-bind "$backing/libexec" /usr/libexec --dir /etc --ro-bind "$tmp_dir/passwd" /etc/passwd)
bwrap "${args[@]}" -- /bin/sh -c '/bin/echo hello-from-full-profile; /bin/ip link show lo; /bin/ssh -V'

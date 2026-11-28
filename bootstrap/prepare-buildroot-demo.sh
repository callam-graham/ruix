#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Requires the exact local Buildroot outputs recorded in bootstrap/README.md.
cache_dir=${RUIX_BOOTSTRAP_DIR:-"${XDG_CACHE_HOME:-$HOME/.cache}/ruix-phase3"}
store_dir="$cache_dir/source-store"
helper_dir="$cache_dir/helper-target/x86_64-unknown-linux-gnu/release"
ruix=target/debug/ruix
bootstrap/prepare-rust-demo.sh
"$ruix" import-seed "$cache_dir/output/images/x86_64-buildroot-linux-musl_sdk-buildroot.tar.gz" d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406 buildroot-sdk --store "$store_dir"
"$ruix" import-seed bootstrap/examples/hello.c 2393ddb52d0a06a31cbc550ce870c4bd18780917878bcfad2ff609ca61b95cd7 hello-c-source --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-profile" b06ceba28fea6cccffda1274aa68021b6f878f30efc65ea204b372bda62df85f profile-helper --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/bin/busybox" b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d busybox --store "$store_dir"
"$ruix" import-seed "$cache_dir/output/target/lib/libc.so" 54e966cc767c4ecd36ace6cfcfea3ffcb4c725bd078aed3f7995c14f20a0b440 musl-loader --store "$store_dir"
"$ruix" build bootstrap/examples/c-hello.scm --store "$store_dir"
"$ruix" fetch-source https://static.rust-lang.org/dist/2026-09-03/cargo-1.98.1-x86_64-unknown-linux-gnu.tar.xz ea1de9f9e23107d97ee2b41a72c552f34064a593da503789218387aee59f3ba4 cargo-source --store "$store_dir"
"$ruix" build bootstrap/examples/cargo-version.scm --store "$store_dir"
tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -C bootstrap/examples/cargo-hello -cf "$cache_dir/cargo-hello.tar" .
"$ruix" import-seed "$cache_dir/cargo-hello.tar" 7ccdebc6201a38ca358ee9b6b56ed1f531f80c68dca4a0597de05688f5436a23 cargo-project --store "$store_dir"
"$ruix" import-seed "$helper_dir/ruix-cargo-hello" 14ae49561629f14bdedc4ba44627a4c0841269e21fe6c0ef1931ea646afe2a80 cargo-helper --store "$store_dir"
"$ruix" build bootstrap/examples/cargo-hello.scm --store "$store_dir"
profile=$("$ruix" build bootstrap/examples/bootstrap-profile.scm --store "$store_dir" | tail -n 1)
printf '%s\n' "$profile"
closure_output=$("$ruix" closure "$profile" --store "$store_dir")
mapfile -t closure <<< "$closure_output"
bwrap_args=(--unshare-all --die-with-parent --dir /ruix --dir /ruix/store)
for logical in "${closure[@]}"; do
  bwrap_args+=(--ro-bind "$store_dir${logical#/ruix}" "$logical")
done
profile_backing="$store_dir${profile#/ruix}"
bwrap_args+=(--ro-bind "$profile_backing/bin" /bin --ro-bind "$profile_backing/lib" /lib)
bwrap "${bwrap_args[@]}" -- /bin/sh -c 'echo hello from profile shell; /bin/hello'

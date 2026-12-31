#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:?set Android NDK directory}"
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$bin:$PATH"
echo "target features stripped_bytes packages_including_probe"
for target in x86_64-unknown-linux-gnu aarch64-linux-android x86_64-linux-android; do
    if [[ "$target" == *android ]]; then
        key=${target//-/_}
        export "CC_$key=$bin/${target}26-clang" "AR_$key=$bin/llvm-ar"
        export "CARGO_TARGET_${key^^}_LINKER=$bin/${target}26-clang"
    fi
    for mode in aws rust aws,rust; do
        cargo build --locked --release --target "$target" --features "$mode"
        file="target/$target/release/provider-check"
        cp "$file" "target/$target/$mode-probe"
        if [[ "$target" == *gnu ]]; then "$file"; fi
        echo "$target $mode $(stat -c %s "$file") $(cargo tree --locked --target "$target" --features "$mode" -e normal,build --prefix none --format '{p}' | sed 's/ (\*)$//' | sort -u | wc -l)"
    done
    cargo test --locked --release --no-run --target "$target" --features aws,crux \
        --message-format=json | python3 -c '
import json,shutil,sys
tests = [m["executable"] for m in map(json.loads,sys.stdin)
         if m["reason"]=="compiler-artifact" and m["profile"]["test"] and m["executable"]]
if len(tests)!=1:
    raise SystemExit("expected one provider test executable")
shutil.copy(tests[0],sys.argv[1])
' "target/$target/tests-probe"
    if [[ "$target" == *gnu ]]; then "target/$target/tests-probe" >&2; fi
done

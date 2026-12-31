#!/bin/bash
set -eu
cd "$(dirname "$0")"
mkdir -p target/corpus target/failures
python3 - <<'PY'
from pathlib import Path
for i,(stage,kind,n) in enumerate([(0,1,1248),(3,2,1152),(4,3,32),(7,4,32),(8,5,1),(8,5,16384),(8,6,0)]):
    data = bytes([stage,kind])+n.to_bytes(2,'big')+bytes(n+(24 if kind>=5 else 0))
    Path(f'target/corpus/start{i}').write_bytes(data)
PY
cargo rustc --locked --release --bin draft-fuzz -- -Cpasses=sancov-module \
    -Cllvm-args=-sanitizer-coverage-level=3 -Cllvm-args=-sanitizer-coverage-trace-compares \
    -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table
target/release/draft-fuzz -seed=41 -runs="${1:-50000}" -max_len=16412 -timeout=10 \
    -artifact_prefix=target/failures/ target/corpus

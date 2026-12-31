#!/usr/bin/env bash
# Offline fixtures plus disposable loopback. Never binds on the host.
set -euo pipefail
cd "$(dirname "$0")"
verifier=${VERUS:-verus}
command -v "$verifier" >/dev/null || { echo 'Set VERUS to the pinned Verus executable' >&2; exit 1; }
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-features --all-targets -- -D warnings
cargo test --locked --release -p ruix-transport
for features in rust aws,rust aws,crux integrated; do
    cargo test --locked --release --features "$features"
done
reference=(cargo run --locked --release --features aws,crux --example reference)
"${reference[@]}" | cmp - draft0.txt
for profile in draft1 wire1; do
    "${reference[@]}" -- "$profile" | cmp - "$profile.txt"
done
for proof in ../../../crates/connect/verification/*.rs; do
    echo "$proof"
    "$verifier" "$proof"
done
python3 revoke.py
PEERS_RECOVERY=bounded PEERS_CONTROLLER=adaptive python3 peers.py

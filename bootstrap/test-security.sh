#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Phase 17 gate, security maintenance:
# 1. A known CVE in a pinned system package is reported: `ruix lint --cve`
#    checks R2.12's packages against NVD (BusyBox 1.38.0's three 2026 CVEs
#    count as fixed by its vendored patch), and the same BusyBox pinned
#    without the patch is reported as vulnerable.
# 2. A graft applied to a library reaches its dependants without naming
#    them, and 3. `ruix challenge` reports a tampered substitute (signed by
#    a trusted key, with different content); `ruix build --check` rebuilds
#    bit for bit (cargo test -p ruix-cli --test phase17_security).
# Needs network (NVD) and Bubblewrap.
cargo build -q -p ruix-cli
ruix=target/debug/ruix
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "== 1. CVEs in R2.12's packages (NVD)"
"$ruix" lint --cve scheme/chains/r2-system.scm > "$work/r2.txt" 2> "$work/r2.err" || true
grep -E '^note: busybox-1.38.0: fixed by vendored patches: CVE-2026-38753, CVE-2026-38754, CVE-2026-38755$' "$work/r2.txt"
echo "open CVEs by package:"
grep -E '^error: [^:]+: CVE-' "$work/r2.txt" | cut -d: -f2 | sort | uniq -c
tail -n 2 "$work/r2.err"

echo "== the same BusyBox without its patch"
seed_hash=ae71ba8748d3baa87468fc22a1d38006a917c97bf8033cda714d9585944ddd9c
cat > "$work/unpatched.scm" <<EOF
(module (origin "writer" "$seed_hash")
        (text-file "busybox-1.38.0" "x86_64-unknown-linux-gnu" "writer" "an unpatched BusyBox 1.38.0")
        (security-identity "busybox-1.38.0" "cpe:2.3:a:busybox:busybox:1.38.0")
        (root "busybox-1.38.0" "out"))
EOF
if "$ruix" lint --cve "$work/unpatched.scm" > "$work/unpatched.txt" 2>&1; then
  echo "the unpatched BusyBox was not reported" >&2; exit 1
fi
grep -E '^error: busybox-1.38.0: CVE-2026-3875[345]' "$work/unpatched.txt"
echo "reported: $(grep -c '^error: busybox-1.38.0: CVE-' "$work/unpatched.txt") open CVE(s) in the unpatched BusyBox"

echo "== 2, 3. Grafts reaching dependants; build --check; challenge"
cargo test -q -p ruix-cli --test phase17_security -- --nocapture 2>&1 | grep -E "test result|^test "
echo "Phase 17 security gate passed"

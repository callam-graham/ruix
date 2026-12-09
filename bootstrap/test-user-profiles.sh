#!/bin/sh
# Phase 10 gate with real packages, as an ordinary user: install
# core-profile and zlib from the R2.12 system module into a user profile
# (substituted from the signed releases), roll back, run BusyBox from the
# profile in a container shell that sees only the profile's closure, and
# pack core-profile as an OCI image that each available container runtime
# (docker, podman) loads and runs.
#
# Environment: RUIX (default target/debug/ruix), RUIX_SUBSTITUTE_URLS
# (space-separated release URLs; required), BWRAP (default /usr/bin/bwrap).
set -eu
ruix=$(realpath "${RUIX:-target/debug/ruix}")
module=$(realpath scheme/chains/system-x86_64.scm)
work=$(mktemp -d "${TMPDIR:-/tmp}/ruix-profiles.XXXXXX")
trap 'chmod -R u+w "$work" 2>/dev/null; rm -rf "$work"' EXIT
export RUIX_CONFIG_DIR="$work/config" RUIX_STATE_DIR="$work/state" LC_ALL=C
mkdir -p "$RUIX_CONFIG_DIR"
{
    echo "[substitutes]"
    for url in $RUIX_SUBSTITUTE_URLS; do echo "url = $url"; done
    echo "trusted-key = $(grep -v '^#' keys/substitutes.pub | head -n1)"
} > "$RUIX_CONFIG_DIR/substitutes"
bwrap=${BWRAP:-/usr/bin/bwrap}
r() { "$ruix" "$@"; }

echo "user: $(id -un) (uid $(id -u))"
r install "$module:core-profile" --bwrap "$bwrap" | sed -n 1p
r install "$module:zlib-1.3.2" --bwrap "$bwrap" | sed -n 1p
test -L "$RUIX_STATE_DIR/profiles/default/current/lib/libz.a" || { echo "zlib not in profile" >&2; exit 1; }
r roll-back
test ! -L "$RUIX_STATE_DIR/profiles/default/current/lib/libz.a" || { echo "rollback kept zlib" >&2; exit 1; }
echo "roll-back: generation 2 (core-profile, zlib) -> 1 (core-profile)"
r list-generations | sed "s|$module|scheme/chains/system-x86_64.scm|"

# The container shell sees the closure of core-profile and nothing else.
inside=$(r shell --profile default --container -- busybox ls /ruix/store)
closure=$(r closure --store "$RUIX_STATE_DIR/store" \
    "$(sed -n 's/.*"path": "\(.*core-profile-out\)".*/\1/p' "$RUIX_STATE_DIR/profiles/default/1.json")" |
    sed 's|^/ruix/store/||')
[ "$inside" = "$closure" ] || { echo "container store differs:"; echo "$inside"; echo "--"; echo "$closure"; exit 1; } >&2
echo "container /ruix/store = closure of core-profile ($(echo "$closure" | wc -l) objects)"
for host in /usr /etc /var /root; do
    if r shell --profile default --container -- busybox test -e "$host"; then
        echo "container sees $host" >&2; exit 1
    fi
done
echo "container: /usr, /etc, /var and /root are absent (only the current directory is shared)"
r shell --profile default --container -- busybox sh -c 'echo "container sh: $(busybox uname -s) $(echo ok)"'

# An OCI image of core-profile, run by every runtime present.
r pack "$module:core-profile" --format oci --tag ruix-core:gate \
    --output "$work/core.tar" --bwrap "$bwrap" > /dev/null
echo "image: $(sha256sum < "$work/core.tar" | cut -d' ' -f1)  core.tar"
r pack "$module:core-profile" --format oci --tag ruix-core:gate \
    --output "$work/again.tar" --bwrap "$bwrap" > /dev/null
cmp "$work/core.tar" "$work/again.tar" && echo "image: packed twice, identical"
ran=0
for runtime in docker podman; do
    command -v "$runtime" > /dev/null || continue
    "$runtime" load -i "$work/core.tar" > /dev/null
    out=$("$runtime" run --rm ruix-core:gate busybox echo "hello from ruix")
    [ "$out" = "hello from ruix" ] || { echo "$runtime printed: $out" >&2; exit 1; }
    echo "$runtime: $("$runtime" --version | head -n1): $out"
    ran=$((ran + 1))
done
[ "$ran" -gt 0 ] || echo "no container runtime available: OCI run not checked"

#!/usr/bin/env bash
# Disposable Linux test only. The argument is a pinned, noninteractive SSH wrapper.
set -euo pipefail
cd "$(dirname "$0")"
test "$#" = 2 || { echo "usage: bash two-host.sh ssh-wrapper expected-hostname" >&2; exit 2; }
export CONNECT_SSH=$1
[[ $("$CONNECT_SSH" 'cat /etc/hostname') == "$2" && -n $2 ]]
read -r CONNECT_LOCAL _ CONNECT_REMOTE _ <<< "$("$CONNECT_SSH" 'echo "$SSH_CONNECTION"')"
export CONNECT_LOCAL CONNECT_REMOTE
mkdir -p ../../../target
local_dir=$(mktemp -d "$PWD/../../../target/connect-lab.XXXXXXXX")
export TMPDIR=$local_dir
cleanup() {
    rm -rf -- "$local_dir"
    if [[ ${CONNECT_DIR:-} =~ ^/tmp/connect-lab\.[[:alnum:]]{8}$ ]]; then
        "$CONNECT_SSH" "rm -rf -- '$CONNECT_DIR'"
    fi
}
unset CONNECT_DIR
trap cleanup EXIT
bash lab-build.sh "$local_dir"
CONNECT_DIR=$("$CONNECT_SSH" 'mktemp -d /tmp/connect-lab.XXXXXXXX')
[[ $CONNECT_DIR =~ ^/tmp/connect-lab\.[[:alnum:]]{8}$ ]]
export CONNECT_DIR
sum=$(sha256sum "$local_dir/probe" | cut -d' ' -f1)
"$CONNECT_SSH" "set -eu
cd '$CONNECT_DIR'
cat > probe
echo '$sum  probe' | sha256sum -c -
chmod 555 probe
mkdir -m 700 work
chown 65534:65534 work
chmod 711 .
TMPDIR='$CONNECT_DIR/work' timeout 90 chroot --userspec=65534:65534 --groups=65534 / '$CONNECT_DIR/probe' freshness::authority --skip two_host" < "$local_dir/probe"
"$local_dir/probe" --ignored --list | grep -Fx "handshake::freshness::authority::two_host::driver: test"
timeout 180 "$local_dir/probe" --ignored --exact handshake::freshness::authority::two_host::driver --nocapture

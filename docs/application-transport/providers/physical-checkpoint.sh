#!/usr/bin/env bash
# Stages a private probe or waits at ONE checkpoint. No power controls.
set -euo pipefail
cd "$(dirname "$0")"
[[ $# == 3 || $# == 4 ]] || { echo "usage: $0 wrapper hostname rehearse|stage|write|advance|reserve|hold|check [directory]" >&2; exit 2; }
remote=$1
action=$3
[[ -n $2 && $("$remote" 'cat /etc/hostname') == "$2" ]]
base=/var/lib/connect-lab
mode=manual
case "$action" in
    stage|rehearse)
        [[ $# == 3 ]]
        mkdir -p ../../../target
        tmp=$(mktemp -d ../../../target/connect-build.XXXXXXXX)
        trap 'rm -rf -- "$tmp"' EXIT
        bash lab-build.sh "$tmp"
        "$tmp/probe" --ignored --list | grep -Fx 'handshake::freshness::authority::physical_checkpoint: test'
        [[ $action != rehearse ]] || mode=rehearse
        sum=$(sha256sum "$tmp/probe" | cut -d' ' -f1)
        dir=$("$remote" "mktemp -d $base.XXXXXXXX")
        [[ $dir =~ ^/var/lib/connect-lab\.[[:alnum:]]{8}$ ]]
        echo "Directory $dir, probe SHA256 $sum"
        "$remote" "set -eu
cd '$dir'
cat > probe
echo $mode > mode
echo '$sum  probe' > SHA256SUMS
sha256sum -c SHA256SUMS
chmod 555 probe
mkdir -m 700 work
chown 65534:65534 work
chmod 711 .
sync -f ." < "$tmp/probe"
        if [[ $action == stage ]]; then exit 0; fi
        steps=(write advance reserve hold check)
        ;;
    write|advance|reserve|hold|check)
        dir=${4:-}
        [[ $dir =~ ^/var/lib/connect-lab\.[[:alnum:]]{8}$ ]]
        steps=("$action")
        ;;
    *) exit 2 ;;
esac
for step in "${steps[@]}"; do
    echo "Starting $step ($mode)"
    "$remote" "set -eu
cd '$dir'
grep -Fx $mode mode
sha256sum -c SHA256SUMS
CONNECT_BOOT=$step CONNECT_MODE=$mode TMPDIR='$dir/work' \
chroot --userspec=65534:65534 --groups=65534 / \
'$dir/probe' --ignored --exact handshake::freshness::authority::physical_checkpoint --nocapture"
done
if [[ $mode == rehearse ]]; then
    "$remote" "rm -rf -- '$dir'"
fi

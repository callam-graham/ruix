#!/bin/sh
set -eu
# Require a disposable network namespace. Do not modify the host qdisc.
test "$(ip -o link show | cut -d: -f2 | tr -d " ")" = lo
ip link set lo mtu 1500 up
tc qdisc add dev lo root netem delay 40ms loss random "$1" limit 10000
exec "$2"

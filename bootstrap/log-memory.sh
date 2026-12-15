#!/bin/sh
# Logs memory, swap and free disk each minute, for CI build steps whose
# runner may die without a log of its own (run it in the background).
while sleep 60; do
    free -m | awk '/^Mem/ {m = $3; a = $7} /^Swap/ {s = $3}
        END {printf "memory: %s MB used, %s MB available, %s MB swap; ", m, a, s}'
    df -h --output=avail / | tail -1 | sed 's/^ */disk: /; s/$/ available/'
done

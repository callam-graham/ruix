#!/bin/sh
# Phase 9 gate: pull the ruix channel into fresh configuration and state
# directories, check rollback, check that a fork's unsigned and
# unauthorised commits are refused, and print the SHA-256 of every chain
# module's IR evaluated from the channel. Run it on two machines at the
# same commit (RUIX_CHANNEL_COMMIT) and compare the module lines.
#
# Environment: RUIX (ruix binary, default target/debug/ruix),
# RUIX_CHANNEL_URL (default the GitHub repository), RUIX_CHANNEL_COMMIT
# (default the branch head), RUIX_SSH_KEYGEN_PQ (an OpenSSH 10.6 ssh-keygen,
# optional: also refuse an unauthorised hybrid key). Needs git, ssh-keygen
# and network access.
set -eu
ruix=$(realpath "${RUIX:-target/debug/ruix}")
url=${RUIX_CHANNEL_URL:-https://github.com/callam-graham/ruix.git}
here=$(dirname "$(realpath "$0")")
. "$here/../keys/channel-introduction"
work=$(mktemp -d "${TMPDIR:-/tmp}/ruix-channel.XXXXXX")
trap 'rm -rf "$work"' EXIT
export RUIX_CONFIG_DIR="$work/config" RUIX_STATE_DIR="$work/state"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 LC_ALL=C
mkdir -p "$RUIX_CONFIG_DIR"
channels() {
    printf '[channel ruix]\nurl = %s\nbranch = main\nintroduction = %s\nsigner = %s\n' \
        "$1" "$introduction" "$signer"
}
channels "$url" > "$RUIX_CONFIG_DIR/channels"
commit_of() { "$ruix" describe | awk '$1 == "ruix" { print $2 }'; }

# Generation 1 at the introduction, generation 2 at the commit under test.
"$ruix" pull --commit "ruix=$introduction" >&2
pin=
[ -n "${RUIX_CHANNEL_COMMIT:-}" ] && pin="--commit ruix=$RUIX_CHANNEL_COMMIT"
# shellcheck disable=SC2086
"$ruix" pull $pin >&2
commit=$(commit_of)
if [ "$commit" != "$introduction" ]; then
    "$ruix" pull --rollback >&2
    [ "$(commit_of)" = "$introduction" ] || { echo "rollback failed" >&2; exit 1; }
    "$ruix" pull --switch-generation 2 >&2
    [ "$(commit_of)" = "$commit" ] || { echo "switch failed" >&2; exit 1; }
    echo "rollback: generation 2 ($commit) -> 1 ($introduction) -> 2"
fi

# A fork with one more commit, unsigned and then signed by an unknown key.
git clone --quiet --branch main "$url" "$work/fork"
git -C "$work/fork" reset --quiet --hard "$commit"
git -C "$work/fork" -c user.name=fork -c user.email=fork@example.invalid \
    commit --quiet --allow-empty --no-gpg-sign -m unsigned
channels "$work/fork" > "$work/fork-channels"
refused() {
    if out=$("$ruix" pull --channels "$work/fork-channels" 2>&1); then
        echo "fork commit was accepted: $out" >&2
        exit 1
    fi
    echo "$out" | grep -q "$1" || { echo "unexpected refusal: $out" >&2; exit 1; }
    echo "refused ($2): $(echo "$out" | tail -n1)"
}
refused "is not signed" unsigned
# The channel is introduced by a post-quantum key: a classical signature
# is refused whoever made it.
ssh-keygen -q -t ed25519 -N "" -C intruder -f "$work/intruder"
git -C "$work/fork" -c user.name=fork -c user.email=fork@example.invalid \
    -c gpg.format=ssh -c user.signingkey="$work/intruder" \
    commit --quiet --amend --allow-empty -S -m classical
refused "classical signature" classical
# A hybrid key the channel does not authorise (needs OpenSSH 10.6's
# ssh-keygen: RUIX_SSH_KEYGEN_PQ).
if [ -n "${RUIX_SSH_KEYGEN_PQ:-}" ]; then
    (cd "$work" && "$RUIX_SSH_KEYGEN_PQ" -q -t mldsa44-ed25519 -N "" -C intruder -f "$work/intruder-pq")
    git -C "$work/fork" -c user.name=fork -c user.email=fork@example.invalid \
        -c gpg.format=ssh -c gpg.ssh.program="$RUIX_SSH_KEYGEN_PQ" \
        -c user.signingkey="$work/intruder-pq" \
        commit --quiet --amend --allow-empty -S -m unauthorised
    refused "not authorised by its parent" unauthorised
fi
[ "$(commit_of)" = "$commit" ] || { echo "a refused pull changed the generation" >&2; exit 1; }

echo "channel ruix $commit"
tree="$RUIX_STATE_DIR/trees/$commit"
for module in $(cd "$tree" && ls scheme/chains/*.scm); do
    printf '%s  %s\n' "$("$ruix" eval --channel ruix "$module" | sha256sum | cut -d' ' -f1)" "$module"
done

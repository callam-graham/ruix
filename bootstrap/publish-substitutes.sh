#!/usr/bin/env bash
# Publish a chain stage's outputs as signed substitutes, to the GitHub
# release `substitutes-<stage>` (created if missing). Run by chain.yml after
# a stage builds. Every output registered in the store is published unless
# some `substitutes-*` release already has it: the stage's roots with their
# runtime closures, and also the build-time tools, so that later recipes
# can build on the chain from substitutes alone (the first run after this
# change publishes the earlier stages' build-time outputs too).
#
#   bootstrap/publish-substitutes.sh <stage> <roots-file> <store-dir>
#
# Needs RUIX (the ruix binary), RUIX_SUBSTITUTE_KEY (the secret signing
# key's text), GH_TOKEN with contents: write, and GITHUB_REPOSITORY.
# Outputs already in a release (by their .info document) are skipped;
# parts are uploaded before info documents, so a client never sees a
# document whose parts are missing (an interrupted upload leaves only
# unreferenced parts, which the next run reuses).
set -euo pipefail
stage=$1 roots=$2 store=$3
: "${RUIX:?}" "${RUIX_SUBSTITUTE_KEY:?}" "${GITHUB_REPOSITORY:?}"
tag="substitutes-$stage"
# The workflow token has an hourly API allowance shared by every job of
# the repository; wait for its reset rather than fail a stage.
left=$(gh api rate_limit --jq '.resources.core.remaining' 2>/dev/null || echo 1000)
if [ "$left" -lt 200 ]; then
  reset=$(gh api rate_limit --jq '.resources.core.reset')
  wait=$(( reset - $(date +%s) + 5 ))
  if [ "$wait" -gt 0 ] && [ "$wait" -le 3700 ]; then
    echo "GitHub API allowance low ($left requests left): waiting ${wait}s for its reset"
    sleep "$wait"
  fi
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s\n' "$RUIX_SUBSTITUTE_KEY" > "$work/key"
dir="$work/out"
mkdir "$dir"
if ! gh release view "$tag" --repo "$GITHUB_REPOSITORY" >/dev/null 2>&1; then
  gh release create "$tag" --repo "$GITHUB_REPOSITORY" --latest=false \
    --title "Substitutes: $stage" \
    --notes "Signed ruix substitutes for the $stage chain stage, published by chain.yml. It holds only outputs no other substitutes-* release has, so pass every substitutes-* release: ruix build --substitute-urls \"https://github.com/$GITHUB_REPOSITORY/releases/download/$tag ...\" --trusted-keys keys/substitutes.pub"
fi
gh release view "$tag" --repo "$GITHUB_REPOSITORY" --json assets --jq '.assets[].name' \
  | sort > "$work/existing"
# `ruix publish` skips an output whose info document is in its directory:
# an empty file named after each one already released is enough. Asset
# names are listed (one query per release) rather than the documents
# downloaded: one API request per document went past the workflow
# token's hourly limit once stages took minutes instead of hours.
gh release list --repo "$GITHUB_REPOSITORY" --limit 1000 --json tagName --jq '.[].tagName' \
  | { grep '^substitutes-' || true; } > "$work/releases"
while read -r release; do
  gh release view "$release" --repo "$GITHUB_REPOSITORY" --json assets --jq '.assets[].name'
done < "$work/releases" | { grep '\.info$' || true; } | sort -u > "$work/known"
[ -s "$work/known" ] || [ ! -s "$work/releases" ] \
  || { echo "no info documents listed from $(wc -l < "$work/releases") release(s)" >&2; exit 1; }
(cd "$dir" && xargs -r touch < "$work/known")
# The roots, then every other registered output.
python3 -I -c 'import sqlite3, sys
for (path,) in sqlite3.connect(sys.argv[1]).execute("SELECT path FROM outputs ORDER BY path"):
    print(path)' "$store/metadata.sqlite" | cat "$roots" - | awk '!seen[$0]++' > "$work/paths"
mapfile -t paths < "$work/paths"
if [ "${#paths[@]}" -eq 0 ]; then
  echo "no outputs in $store: nothing to publish"
  exit 0
fi
"$RUIX" publish "${paths[@]}" --secret-key "$work/key" --to "$dir" --store "$store"
ls "$dir" | sort | comm -13 "$work/known" - | comm -13 "$work/existing" - > "$work/new"
grep -v '\.info$' "$work/new" > "$work/new-parts" || true
grep '\.info$' "$work/new" > "$work/new-infos" || true
upload() {
  # Batches keep each command line short.
  xargs -r -n 20 bash -c 'cd "$0" && gh release upload "$1" --repo "$2" "${@:3}"' \
    "$dir" "$tag" "$GITHUB_REPOSITORY" < "$1"
}
upload "$work/new-parts"
upload "$work/new-infos"
echo "published $(wc -l < "$work/new-infos") output(s), $(wc -l < "$work/new-parts") part(s) to $tag"

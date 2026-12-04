#!/usr/bin/env bash
# Publish the runtime closure of a chain stage's roots as signed
# substitutes, to the GitHub release `substitutes-<stage>` (created if
# missing). Run by chain.yml after a stage builds.
#
#   bootstrap/publish-substitutes.sh <stage> <roots-file> <store-dir>
#
# Needs RUIX (the ruix binary), RUIX_SUBSTITUTE_KEY (the secret signing
# key's text), GH_TOKEN with contents: write, and GITHUB_REPOSITORY.
# Outputs already in the release (by their .info document) are skipped;
# parts are uploaded before info documents, so a client never sees a
# document whose parts are missing (an interrupted upload leaves only
# unreferenced parts, which the next run reuses).
set -euo pipefail
stage=$1 roots=$2 store=$3
: "${RUIX:?}" "${RUIX_SUBSTITUTE_KEY:?}" "${GITHUB_REPOSITORY:?}"
tag="substitutes-$stage"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s\n' "$RUIX_SUBSTITUTE_KEY" > "$work/key"
dir="$work/out"
mkdir "$dir"
if ! gh release view "$tag" --repo "$GITHUB_REPOSITORY" >/dev/null 2>&1; then
  gh release create "$tag" --repo "$GITHUB_REPOSITORY" --latest=false \
    --title "Substitutes: $stage" \
    --notes "Signed ruix substitutes for the $stage chain stage, published by chain.yml. Use with: ruix build --substitute-urls https://github.com/$GITHUB_REPOSITORY/releases/download/$tag --trusted-keys keys/substitutes.pub"
fi
gh release view "$tag" --repo "$GITHUB_REPOSITORY" --json assets --jq '.assets[].name' \
  | sort > "$work/existing"
# Existing info documents make `ruix publish` skip those outputs.
{ grep '\.info$' "$work/existing" || true; } | while read -r name; do
  gh release download "$tag" --repo "$GITHUB_REPOSITORY" -p "$name" -D "$dir"
done
mapfile -t paths < "$roots"
"$RUIX" publish "${paths[@]}" --secret-key "$work/key" --to "$dir" --store "$store"
ls "$dir" | sort | comm -13 "$work/existing" - > "$work/new"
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

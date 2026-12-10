#!/usr/bin/env bash
# Mirror every pinned source (seed) in a chain store to GitHub releases, so
# a source whose upstream disappears can still be fetched (Phase 14). A
# source is the asset `<sha256>` of the release `sources-<first hex digit
# of sha256>`; ruix builds find it with the mirror template
#
#   https://github.com/<repository>/releases/download/sources-{prefix}/{sha256}
#
# (`source-mirror` in a substitutes file, or `ruix build --source-mirrors`).
# The bytes need no signature: ruix checks them against the hash pinned in
# the recipe. Run by chain.yml after a stage builds.
#
#   bootstrap/publish-sources.sh <store-dir>
#
# Needs GH_TOKEN with contents: write and GITHUB_REPOSITORY.
set -euo pipefail
store=$1
: "${GITHUB_REPOSITORY:?}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
python3 -I -c 'import sqlite3, sys
for (path, sha) in sqlite3.connect(sys.argv[1]).execute("SELECT path, sha256 FROM seeds ORDER BY sha256"):
    print(sha, path.rsplit("/", 1)[1])' "$store/metadata.sqlite" > "$work/seeds"
published=0
for prefix in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do
  tag="sources-$prefix"
  grep "^$prefix" "$work/seeds" > "$work/want" || continue
  if ! gh release view "$tag" --repo "$GITHUB_REPOSITORY" >/dev/null 2>&1; then
    gh release create "$tag" --repo "$GITHUB_REPOSITORY" --latest=false \
      --title "Source mirror: $prefix" \
      --notes "Pinned source archives for ruix recipes, named by SHA-256 (those starting with $prefix), published by chain.yml. ruix fetches them when upstream fails: source-mirror = https://github.com/$GITHUB_REPOSITORY/releases/download/sources-{prefix}/{sha256}"
  fi
  gh release view "$tag" --repo "$GITHUB_REPOSITORY" --json assets --jq '.assets[].name' \
    | sort > "$work/existing"
  mkdir -p "$work/up"
  : > "$work/new"
  while read -r sha base; do
    # Tree seeds (Git sources) are directories; they are not mirrored yet.
    [[ -f $store/store/$base ]] || continue
    if ! grep -qx "$sha" "$work/existing"; then
      # The asset is named by its hash alone; a hard link gives that name.
      ln -f "$store/store/$base" "$work/up/$sha" 2>/dev/null || cp "$store/store/$base" "$work/up/$sha"
      echo "$sha" >> "$work/new"
    fi
  done < "$work/want"
  if [[ -s $work/new ]]; then
    xargs -r -n 20 bash -c 'cd "$0" && gh release upload "$1" --repo "$2" "${@:3}"' \
      "$work/up" "$tag" "$GITHUB_REPOSITORY" < "$work/new"
    published=$((published + $(wc -l < "$work/new")))
  fi
  rm -rf "$work/up"
done
echo "mirrored $published new source(s)"

#!/usr/bin/env bash
# Phase 8 gate: substitution from the real published releases.
#
# 1. A fresh store substitutes the R2.12 system entry
#    (scheme/chains/system-x86_64.scm) from the substitutes-* releases over
#    HTTPS with nothing built.
# 2. From a local mirror of core-profile's signed info document and archive,
#    each of these is refused and core-profile is built locally instead, to
#    the published content hash: a tampered archive part, an altered info
#    document (original signature), an unsigned document, a document signed
#    by an untrusted key, and a document validly signed by a trusted key that
#    claims the wrong content hash. The unmodified mirror is accepted.
# 3. A sample (zlib, OpenSSH and core-profile, and with them the chain's
#    early steps, which the substituted store lacks) is rebuilt locally
#    without substitutes and matches the published content hashes and the
#    R2.12 reproducibility record.
#
# Needs network, Bubblewrap, python3 and openssl (Ed25519 signing for the
# forged documents). Environment:
#   RUIX                  ruix binary (default: target/release/ruix)
#   RUIX_BWRAP            Bubblewrap (default: /usr/bin/bwrap)
#   RUIX_SUBSTITUTE_URLS  substitute base URLs (default: every substitutes-*
#                         release of RUIX_SUBSTITUTE_REPO, via gh)
#   RUIX_SUBSTITUTE_REPO  default callam-graham/ruix
#   RUIX_KEEP_WORK=1      keep the work directory
set -euo pipefail
cd "$(dirname "$0")/.."
repo_root=$PWD
ruix=$(realpath "${RUIX:-target/release/ruix}")
bwrap=${RUIX_BWRAP:-/usr/bin/bwrap}
keys=$repo_root/keys/substitutes.pub
for tool in python3 openssl "$bwrap"; do
  command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 77; }
done
if [[ -n ${RUIX_SUBSTITUTE_URLS:-} ]]; then
  urls=$RUIX_SUBSTITUTE_URLS
else
  gh_repo=${RUIX_SUBSTITUTE_REPO:-callam-graham/ruix}
  urls=$(gh release list -R "$gh_repo" --limit 100 --json tagName \
    -q '.[].tagName | select(startswith("substitutes-"))' |
    sed "s|^|https://github.com/$gh_repo/releases/download/|" | tr '\n' ' ')
fi
[[ -n $urls ]] || { echo "no substitute URLs" >&2; exit 2; }
work=$(mktemp -d)
cleanup() {
  if [[ ${RUIX_KEEP_WORK:-0} == 1 ]]; then echo "kept $work"; return; fi
  chmod -R u+w "$work" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
entry=$repo_root/scheme/chains/system-x86_64.scm
fail() { echo "FAIL: $*" >&2; exit 1; }

# Content hashes of every output in a store, as "path hash" lines.
hashes() {
  python3 -I -c 'import sqlite3, sys
for p, h in sqlite3.connect(sys.argv[1]).execute("SELECT path, hash FROM outputs ORDER BY path"):
    print(p, h)' "$1/metadata.sqlite"
}
summary() { grep -E '^built [0-9]+, substituted [0-9]+, reused [0-9]+' "$1" | tail -n1; }
# An entry module, next to the work files, rooting the named packages of
# scheme/lib/system-x86_64.scm.
module() {
  local out=$1; shift
  local rel
  rel=$(python3 -I -c 'import os, sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' \
    "$repo_root/scheme/lib/system-x86_64.scm" "$(dirname "$out")")
  { printf '(import "%s")\n(module (declarations system-x86_64)' "$rel"
    printf ' (root "%s" "out")' "$@"; printf ')\n'; } > "$out"
}

echo "== 1. genuine substitution from the published releases"
genuine=$work/genuine
"$ruix" build "$entry" --store "$genuine" --bwrap "$bwrap" \
  --substitute-urls "$urls" --trusted-keys "$keys" > "$work/genuine.out" 2> "$work/genuine.err" \
  || { tail -20 "$work/genuine.err"; fail "genuine substitution failed"; }
summary "$work/genuine.err"
[[ $(summary "$work/genuine.err") == "built 0,"* ]] || fail "genuine run built something"
profile=$(grep -- '-core-profile-out$' "$work/genuine.out")
zlib=$(grep -- '-zlib-1.3.2-out$' "$work/genuine.out")
ssh=$(grep -- '-openssh-9.9p2-out$' "$work/genuine.out")

# Build-time inputs of the samples, substituted too, so the local builds
# below need no substitutes and start from published outputs.
"$ruix" eval "$entry" > "$work/plan.json"
# Inputs name derivations by ID (ruix-common's Derivation::id: a domain
# line plus canonical JSON, checked here against the plan's root IDs).
mapfile -t input_names < <(python3 -I - "$work/plan.json" <<'PY'
import hashlib, json, sys
def canon(v):
    if isinstance(v, dict):
        keys = sorted(v, key=lambda k: k.encode("utf-16-be"))
        return "{" + ",".join(json.dumps(k, ensure_ascii=False) + ":" + canon(v[k]) for k in keys) + "}"
    if isinstance(v, list):
        return "[" + ",".join(canon(x) for x in v) + "]"
    return json.dumps(v, ensure_ascii=False, separators=(",", ":"))
def drv_id(d):
    if d["builder"].get("input") == "builtin": domain = "v5"
    elif d.get("phases"): domain = "v4"
    elif d.get("network"): domain = "v3"
    elif not d.get("mounts"): domain = "v1"
    else: domain = "v2"
    return hashlib.sha256(f"ruix-derivation-{domain}\n{canon(d)}".encode()).hexdigest()
plan = json.load(open(sys.argv[1]))
by_id = {drv_id(d): d for d in plan["derivations"]}
if not {r["id"] for r in plan["roots"]} <= by_id.keys():
    sys.exit("derivation IDs do not match the plan's roots")
samples = {"core-profile", "zlib-1.3.2", "openssh-9.9p2"}
names = {by_id[i["id"]]["name"] for d in plan["derivations"] if d["name"] in samples
         for i in d.get("inputs", {}).values() if i.get("kind") == "derivation"}
print("\n".join(sorted(names - samples)))
PY
)
[[ ${#input_names[@]} -gt 0 ]] || fail "no sample inputs found"
module "$work/inputs.scm" "${input_names[@]}"
"$ruix" build "$work/inputs.scm" --store "$genuine" --bwrap "$bwrap" \
  --substitute-urls "$urls" --trusted-keys "$keys" > /dev/null 2> "$work/inputs.err" \
  || { tail -20 "$work/inputs.err"; fail "substituting the samples' inputs failed"; }
# Inputs no release holds (stage0-posix-x86) are built from source here.
echo "sample inputs (${#input_names[@]} packages): $(summary "$work/inputs.err")"
hashes "$genuine" > "$work/genuine.hashes"

# core-profile's genuine info document and archive parts.
base=$(sed -n "s|^ruix: substituting $profile from ||p" "$work/genuine.err")
[[ -n $base ]] || fail "core-profile was not substituted"
mirror=$work/mirror
mkdir "$mirror"
info_name=${profile##*/}.info
curl -fsSL -o "$mirror/$info_name" "$base/$info_name"
while read -r _ part _; do
  curl -fsSL -o "$mirror/$part" "$base/$part"
done < <(grep '^part: ' "$mirror/$info_name")

# A store with everything but the removed outputs: root every other output,
# then collect.
case_store() {
  local store=$1; shift
  cp -a "$genuine" "$store"
  local n=0
  while read -r path _; do
    local skip=0
    for removed in "$@"; do [[ $path == "$removed" ]] && skip=1; done
    (( skip )) && continue
    n=$((n + 1))
    "$ruix" root add "keep-$n" "$path" --store "$store" > /dev/null
  done < "$work/genuine.hashes"
  "$ruix" gc --store "$store" > /dev/null
  for removed in "$@"; do
    [[ ! -e $store/store/${removed#/ruix/store/} ]] || fail "$removed was not collected"
  done
}
# Compare every output of a store with the genuine content hashes.
same_hashes() {
  hashes "$1" | while read -r path hash; do
    grep -qxF "$path $hash" "$work/genuine.hashes" || fail "$path differs from the published output"
  done
}

# Ed25519 signing with openssl from a ruix secret key (<name>:<base64 seed>).
sign() { # sign <secret-key-file> <info-file>: replace its signatures
  python3 -I - "$1" "$2" <<'PY'
import base64, subprocess, sys, tempfile, os
name, seed = open(sys.argv[1]).read().strip().split(":", 1)
seed = base64.b64decode(seed)
der = bytes.fromhex("302e020100300506032b657004220420") + seed
pem = b"-----BEGIN PRIVATE KEY-----\n" + base64.b64encode(der) + b"\n-----END PRIVATE KEY-----\n"
lines = [l for l in open(sys.argv[2]).read().splitlines() if not l.startswith("signature: ")]
message = ("\n".join(lines) + "\n").encode()
with tempfile.TemporaryDirectory() as d:
    open(os.path.join(d, "k.pem"), "wb").write(pem)
    open(os.path.join(d, "m"), "wb").write(message)
    sig = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", os.path.join(d, "k.pem"),
                          "-in", os.path.join(d, "m")], check=True, capture_output=True).stdout
open(sys.argv[2], "w").write(message.decode() + "signature: " + name + ":" + base64.b64encode(sig).decode() + "\n")
PY
}
"$ruix" substitute-key generate ruix-github-1 --secret-out "$work/impostor.key" > "$work/impostor.pub"
"$ruix" substitute-key generate ruix-test-1 --secret-out "$work/test.key" > "$work/test.pub"
cat "$keys" "$work/test.pub" > "$work/keys-with-test"

# run_case <name> <expect: substituted|refused> <trusted-keys> <edit command...>
run_case() {
  local name=$1 expect=$2 trusted=$3; shift 3
  local dir=$work/case-$name
  mkdir "$dir"
  cp -r "$mirror" "$dir/mirror"
  (cd "$dir/mirror" && "$@")
  case_store "$dir/store" "$profile"
  "$ruix" build "$entry" --store "$dir/store" --bwrap "$bwrap" \
    --substitute-urls "file://$dir/mirror" --trusted-keys "$trusted" > /dev/null 2> "$dir/err" \
    || { tail -20 "$dir/err"; fail "$name: build failed"; }
  local result
  result=$(summary "$dir/err")
  if [[ $expect == substituted ]]; then
    [[ $result == "built 0, substituted 1,"* ]] || fail "$name: expected core-profile substituted, got: $result"
    echo "$name: accepted ($result)"
  else
    [[ $result == "built 1, substituted 0,"* ]] || fail "$name: expected a refusal and a local build, got: $result"
    local why
    why=$(grep '^ruix: substitute' "$dir/err" | grep -F "${profile##*/}" | head -n1)
    [[ -n $why ]] || why=$(grep '^ruix: substitute' "$dir/err" | head -n1)
    [[ -n $why ]] || fail "$name: no refusal reported"
    echo "$name: refused and built locally ($result)"
    echo "  ${why#ruix: }"
  fi
  same_hashes "$dir/store"
  chmod -R u+w "$dir" && rm -rf "$dir"
}
part=$(awk '/^part: /{print $2; exit}' "$mirror/$info_name")
other_hash=$(printf 'not the content' | sha256sum | cut -d' ' -f1)
flip_part() { python3 -I -c 'import sys
p = sys.argv[1]; b = bytearray(open(p, "rb").read()); b[len(b) // 2] ^= 1
open(p, "wb").write(bytes(b))' "$part"; }
alter_hash() { sed -i "s/^content-hash: .*/content-hash: $other_hash/" "$info_name"; }
unsign() { sed -i '/^signature: /d' "$info_name"; }
# A document correctly signed by a trusted (test) key whose content hash is
# not the archive's.
forge_wrong_hash() { alter_hash && sign "$work/test.key" "$info_name"; }

echo "== 2. core-profile from a local mirror of its published substitute"
run_case genuine-mirror substituted "$keys" true
run_case tampered-part refused "$keys" flip_part
run_case altered-info refused "$keys" alter_hash
run_case unsigned-info refused "$keys" unsign
run_case untrusted-signer refused "$keys" sign "$work/impostor.key" "$info_name"
run_case trusted-wrong-content-hash refused "$work/keys-with-test" forge_wrong_hash

echo "== 3. local rebuild of a sample without substitutes"
# Without substitutes, ruix build also realises the plan's intermediate
# derivations whose outputs the store lacks (the substituted store holds
# none of the chain's early steps), so this rebuilds the R2.12 chain from
# the stage0 seed as well: about two hours on two cores. Every output is
# compared with the release (where it holds the output) and with
# RUIX_REFERENCE_OUTPUTS (default: the R2.12 reproducibility record).
reference=${RUIX_REFERENCE_OUTPUTS:-$repo_root/docs/phase7-records/r2.12-system/gate/outputs.txt}
case_store "$work/rebuild" "$profile" "$ssh" "$zlib"
"$ruix" build "$entry" --store "$work/rebuild" --bwrap "$bwrap" > /dev/null 2> "$work/rebuild.err" \
  || { tail -20 "$work/rebuild.err"; fail "local rebuild failed"; }
summary "$work/rebuild.err"
python3 -I - "$work/rebuild/metadata.sqlite" "$work/genuine.hashes" "$reference" "$zlib" "$ssh" "$profile" <<'PY' \
  || fail "a locally rebuilt output differs"
import sqlite3, sys
rebuilt = dict(sqlite3.connect(sys.argv[1]).execute("SELECT path, hash FROM outputs"))
release = dict(line.split() for line in open(sys.argv[2]))
record = dict(line.strip().split("|") for line in open(sys.argv[3]) if "|" in line)
bad = [p for p, h in rebuilt.items() if release.get(p, h) != h or record.get(p, h) != h]
for p in sys.argv[4:]:
    if rebuilt.get(p) != release.get(p):
        bad.append(p)
    print(f"rebuilt {p.split('/')[-1]}: {rebuilt.get(p)} (release: {release.get(p)})")
new = [p for p in rebuilt if p not in release]
checked = [p for p in new if p in record]
print(f"{len(rebuilt)} outputs; {sum(p in release for p in rebuilt)} match the release; "
      f"{len(new)} more built here, {len(checked)} of them match the reference record")
if bad or len(checked) != len(new):
    sys.exit("differs or unchecked: " + " ".join(bad + [p for p in new if p not in record]))
PY
echo "substitute trust checks passed"

"""Track per-component Linux normal/build dependencies before running builds."""
import argparse
import hashlib
from collections import defaultdict
import difflib
from pathlib import Path
import re
import subprocess as sp
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / "security/workspace-dependencies.txt"
TARGET = "x86_64-unknown-linux-gnu"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def inventory():
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
    members = {}
    for path in workspace["members"]:
        manifest = tomllib.loads((ROOT / path / "Cargo.toml").read_text())
        members[manifest["package"]["name"]] = path
    vendor = ROOT / "vendor/sized-chunks"
    patch = ROOT / "scheme/lib/bash/sized-chunks-0.6.5.patch"
    digest = hashlib.sha256()
    for path in [patch, vendor / "Cargo.toml", *sorted((vendor / "src").rglob("*"))]:
        if path.is_file():
            digest.update(str(path.relative_to(ROOT)).encode() + b"\0")
            digest.update(hashlib.sha256(path.read_bytes()).digest())
    sums = {}
    for package in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]:
        name, version = package["name"], package["version"]
        if name in members and "source" not in package:
            continue
        if (name, version) == ("sized-chunks", "0.6.5") and "source" not in package:
            continue
        checksum = package.get("checksum", "")
        if package.get("source") != REGISTRY or not re.fullmatch("[0-9a-f]{64}", checksum):
            raise ValueError(f"review source for {name} {version}")
        sums[name, version] = checksum

    profiles = {name: ["-p", name] for name in members}
    profiles["workspace"] = ["--workspace"]
    profiles["private-tls"] = ["-p", "ruix-connect", "--features", "private-tls"]
    uses = defaultdict(set)
    for profile, args in sorted(profiles.items()):
        tree = sp.check_output(["cargo", "tree", "--color", "never", "--locked", "--target", TARGET,
                                "--edges", "normal,build", "--prefix", "depth",
                                "--format", "{p}|{f}", *args], cwd=ROOT, text=True)
        for line in tree.splitlines():
            if not line.strip():
                continue
            depth, name, version, kind, features = re.fullmatch(
                r"(\d+)(\S+) v(\S+)([^|]*)\|(.*)", line.removesuffix(" (*)")).groups()
            if name in members:
                if not (kind.startswith(" (") and kind.endswith(")") and
                        Path(kind[2:-1]).resolve() == (ROOT / members[name]).resolve()):
                    raise ValueError(f"unexpected workspace path for {name}")
                continue
            if (name, version) == ("sized-chunks", "0.6.5"):
                if kind.strip() != f"({vendor})":
                    raise ValueError("expected patched sized-chunks")
                kind = " (vendored)"
            elif (name, version) not in sums:
                raise ValueError(f"missing registry pin for {name} {version}")
            label = profile.removeprefix("ruix-")
            bucket = uses[name, version, kind, features]
            if depth == "1" and profile != "workspace":
                bucket.discard(label)
                bucket.add(label + "*")
            elif label + "*" not in bucket:
                bucket.add(label)
    lines = [f"# {TARGET} normal + build, * direct, separate default builds and private-tls"]
    lines.append("# Profiles " + " ".join(sorted(profiles)))
    for (name, version, kind, features), users in sorted(uses.items()):
        lines.append(f"{name} {version}{kind} [{features}] {' '.join(sorted(users))}")
    lines.append("# Patched sized-chunks source, manifest and R5 patch SHA-256 " + digest.hexdigest())
    lines.append("# Registry checksums, including inactive and test-only lockfile entries")
    lines.extend(f"{name} {version} {digest}" for (name, version), digest in sorted(sums.items()))
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--print", action="store_true", help="emit candidate inventory")
    args = parser.parse_args()
    actual = inventory()
    if args.print:
        sys.stdout.write(actual)
    else:
        expected = BASE.read_text()
        if actual != expected:
            sys.stderr.writelines(difflib.unified_diff(expected.splitlines(True),
                actual.splitlines(True), fromfile="inventory", tofile="current"))
            sys.exit("Dependency changes need review. See docs/dependency-review.md")

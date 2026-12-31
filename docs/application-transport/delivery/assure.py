"""Check the Linux delivery fixture's inputs and optionally rebuild offline twice."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import tomllib


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def inventory():
    overrides = sorted(k for k in os.environ if k.startswith("SMOLTCP_"))
    if overrides:
        raise SystemExit(f"unexpected smoltcp build overrides: {overrides}")
    target = "x86_64-unknown-linux-gnu"
    manifest = tomllib.loads(Path("Cargo.toml").read_text())
    for name, dep in manifest["dependencies"].items():
        version = dep if isinstance(dep, str) else dep["version"]
        if not re.fullmatch(r"=\d+\.\d+\.\d+", version):
            raise SystemExit(f"unreviewed version range for {name}")
    for pkg in tomllib.loads(Path("Cargo.lock").read_text())["package"]:
        if pkg["name"] == manifest["package"]["name"] and "source" not in pkg:
            continue
        if (pkg.get("source") != "registry+https://github.com/rust-lang/crates.io-index"
                or not re.fullmatch("[0-9a-f]{64}", pkg.get("checksum", ""))):
            raise SystemExit(f"unexpected source or checksum for {pkg['name']}")
    lines = [f"{path} {digest(path)}" for path in ("Cargo.toml", "Cargo.lock")]
    for mode in ("noise", "tls", "noise,smoltcp", "tls,smoltcp"):
        tree = sp.check_output([
            "cargo", "tree", "--frozen", "--target", target, "--no-default-features",
            "--features", mode, "--edges", "normal,build", "--prefix", "none",
            "--format", "{p}|{f}",
        ], text=True)
        entries = {line.removesuffix(" (*)").rstrip("|") for line in tree.splitlines()[1:]}
        lines.extend([f"[{target} {mode}]", *sorted(entries)])
    return "\n".join(lines) + "\n"


def rebuild(mode):
    hashes = []
    for _ in range(2):
        with tempfile.TemporaryDirectory(dir="target") as root:
            sp.run(["cargo", "build", "--frozen", "--release", "--bin", "compare",
                    "--target", "x86_64-unknown-linux-gnu", "--target-dir", root,
                    *([] if mode == "noise" else ["--no-default-features", "--features", mode])],
                   env=dict(os.environ, CARGO_INCREMENTAL="0", RUSTC_WRAPPER="",
                            RUSTC_WORKSPACE_WRAPPER=""), check=True)
            hashes.append(digest(Path(root) / "x86_64-unknown-linux-gnu/release/compare"))
            print(mode, hashes[-1], flush=True)
    if hashes[0] != hashes[1]:
        raise SystemExit("release binaries differ")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--print", action="store_true", help="emit a candidate snapshot")
    action.add_argument("--rebuild", action="store_true", help="also compare release binaries")
    args = parser.parse_args()
    snapshot = inventory()
    if args.print:
        print(snapshot, end="")
    elif snapshot != Path("inventory.txt").read_text():
        raise SystemExit("input drift, review diff against python3 assure.py --print")
    elif args.rebuild:
        Path("target").mkdir(exist_ok=True)
        for mode in ("noise", "tls,smoltcp"):
            rebuild(mode)

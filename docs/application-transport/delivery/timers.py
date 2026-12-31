"""Compare stock smoltcp with one experimental timeout change in a disposable build."""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess as sp
import sys
import tempfile


def builds(root):
    meta = json.loads(sp.check_output(["cargo", "metadata", "--format-version", "1",
                                     "--locked", "--features", "smoltcp"]))
    manifest, = [Path(pkg["manifest_path"]) for pkg in meta["packages"]
                 if pkg["name"] == "smoltcp" and pkg["version"] == "0.14.0"]
    shutil.copytree("src", root / "src")
    for name in ["Cargo.toml", "Cargo.lock"]:
        shutil.copy(name, root)
    for floor in (1000, 200):
        if floor == 200:
            shutil.copytree(manifest.parent, root / "smoltcp")
            tcp = root / "smoltcp/src/socket/tcp.rs"
            source = tcp.read_text()
            old = "const RTTE_MIN_RTO: u32 = 1000;"
            if source.count(old) != 1:
                raise RuntimeError("unexpected smoltcp source")
            tcp.write_text(source.replace(old, old.replace("1000", "200")))
            with (root / "Cargo.toml").open("a") as f:
                f.write('\n[patch.crates-io]\nsmoltcp = { path = "smoltcp" }\n')
            sp.run(["cargo", "update", "--offline", "-p", "smoltcp"], cwd=root, check=True)
        sp.run(["cargo", "build", "--frozen", "--release", "--bin", "compare",
                "--target-dir", "target", "--features", "smoltcp"], cwd=root, check=True)
        shutil.copy(root / "target/release/compare", root / str(floor))


def test(root):
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("requires isolated loopback")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    print("case trial floor records MiB/s peak packets gap_ms stalls segments small bytes repeated first_ms", flush=True)
    for case in ["clean", "fast", "timeout", "random"]:
        for trial in range(1, 4):
            for floor in ([1000, 200] if trial % 2 else [200, 1000]):
                shape = "loss 0.5% rate 8mbit" if case == "random" else "rate 20mbit"
                sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                        "delay", "20ms", *shape.split()], check=True)
                env = dict(os.environ, TRACE="1", WINDOW="8", CARRIER="reno", TMPDIR=str(root))
                env.pop("COALESCE", None)
                if case == "timeout":
                    env["COALESCE"] = "1"
                cmd = [root / str(floor)]
                if case in ("fast", "timeout"):
                    cmd.append("loss")
                if case == "random":
                    cmd.append("long")
                r = sp.run(cmd, env=env, capture_output=True, text=True, timeout=100)
                if r.returncode or len(r.stderr.split()) != 5 or len(r.stdout.split()) != 6:
                    raise RuntimeError(r.stderr)
                print(case, trial, floor, r.stdout.strip(), r.stderr.strip(), flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        with tempfile.TemporaryDirectory(dir=".") as work:
            root = Path(work).resolve()
            builds(root)
            sp.run(["unshare", "-Urn", sys.executable, __file__, root], check=True)
    else:
        test(Path(sys.argv[1]))

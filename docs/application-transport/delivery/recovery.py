"""Matched single-loss trace and stripped harness size."""
import os
import socket
import subprocess as sp
import sys
import tempfile
from pathlib import Path

binary = Path("target/x86_64-unknown-linux-gnu/release/compare")
if len(sys.argv) == 1:
    for features in ["noise", "noise,smoltcp"]:
        sp.run(["cargo", "build", "--release", "--locked", "--target", "x86_64-unknown-linux-gnu",
                "--bin", "compare", "--features", features], check=True)
        sp.run(["strip", "-o", "target/measured", binary], check=True)
        print(features, "stripped_bytes", Path("target/measured").stat().st_size, flush=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
print("window coalesce drop records MiB/s peak_bytes packets gap_ms stalls segments under512 data_bytes repeat_bytes first_repeat_ms", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for depth, coalesce in [(8, False), (4, False), (2, False), (8, True)]:
        for loss in [False, True]:
            sp.run("tc qdisc replace dev lo root netem delay 20ms rate 20mbit".split(), check=True)
            env = dict(os.environ, TRACE="1", WINDOW=str(depth), CARRIER="reno", TMPDIR=os.path.abspath(root))
            env.pop("COALESCE", None)
            if coalesce:
                env["COALESCE"] = "1"
            result = sp.run([binary] + (["loss"] if loss else []), capture_output=True, text=True,
                            timeout=100, env=env)
            if result.returncode or len(result.stderr.split()) != 5:
                raise RuntimeError(result.stderr)
            print(depth, int(coalesce), int(loss), result.stdout.strip(), result.stderr.strip(), flush=True)

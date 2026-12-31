"""Exercise the hybrid research profile on isolated loopback only."""
import os
import socket
import subprocess as sp
import sys
import tempfile

if len(sys.argv) == 1:
    sp.run(["cargo", "build", "--locked", "--release", "--no-default-features",
            "--features", "tls,smoltcp", "--bin", "compare"], check=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
print("case trial records MiB/s peak_bytes packets gap_ms stalls", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    env = dict(os.environ, CARRIER="reno", WINDOW="8", TMPDIR=os.path.abspath(root))
    env.pop("COALESCE", None)
    for case, shape in [("clean", "delay 20ms rate 20mbit"),
                        ("drop", "delay 20ms rate 20mbit"),
                        ("jitter", "delay 25ms 5ms distribution normal rate 20mbit"),
                        ("reorder", "delay 20ms reorder 2% rate 20mbit")]:
        for trial in range(1, 4):
            sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                    *shape.split()], check=True)
            cmd = ["target/release/compare"] + (["loss"] if case == "drop" else [])
            result = sp.check_output(cmd, env=env, text=True, timeout=100)
            if len(result.split()) != 6 or not result.startswith("32 "):
                raise RuntimeError(result)
            print(case, trial, result.strip(), flush=True)

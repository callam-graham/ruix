"""Post-confirmation draft records over the separate delivery lab."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import tempfile

os.chdir(Path(__file__).resolve().parent)
if len(sys.argv) == 1:
    sp.run(["cargo", "build", "--locked", "--release", "--no-default-features",
            "--features", "tls,smoltcp", "--bin", "compare"], cwd="../delivery", check=True)
    build = sp.check_output(["cargo", "test", "--locked", "--release", "--features",
                             "rust", "--no-run", "--message-format=json"], text=True)
    binary, = [m["executable"] for m in map(json.loads, build.splitlines())
               if m.get("executable") and m["profile"]["test"]]
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, str(Path(__file__).resolve()), binary])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for path in ("delay", "loss", "reorder"):
        for seed in (41, 42, 43):
            for carrier in ("adaptive", "paced"):
                args = ["delay", "20ms"]
                if path == "reorder":
                    args.extend(["reorder", "2%"])
                sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                        *args, "rate", "20mbit", "seed", str(seed)], check=True)
                env = dict(os.environ, DRAFT_CASE="clean", DRAFT_RELAY="1", CARRIER=carrier,
                           WINDOW="8", TMPDIR=os.path.abspath(root))
                env.pop("DRAFT_LOSS", None)
                if path == "loss":
                    env["DRAFT_LOSS"] = "1"
                result = sp.check_output([sys.argv[1], "--ignored", "isolated_draft", "--nocapture"],
                                         text=True, env=env, timeout=95)
                measurement, = [line for line in result.splitlines() if line.startswith("verified_mib_s=")]
                print(path, seed, carrier, measurement, flush=True)

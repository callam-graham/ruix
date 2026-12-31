"""Draft 1 transport checks. All sockets live inside a fresh namespace."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys

os.chdir(Path(__file__).resolve().parent)
if len(sys.argv) == 1:
    build = sp.check_output(["cargo", "test", "--release", "--locked", "--features",
                             "rust", "--no-run", "--message-format=json"])
    binary, = [m["executable"] for m in map(json.loads, build.splitlines())
               if m.get("executable") and m["profile"]["test"]]
    sp.run(["unshare", "-Urn", sys.executable, __file__, binary], check=True)
    sys.exit()

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("isolated loopback required")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
print("trial case setup_ms records MiB/s max_gap_ms peak_window injected_loss retries close_retries", flush=True)
for trial in range(1, 4):
    for case in ("invalid", "unpaced", "steady", "burst", "setup", "cancel", "close", "receipt", "shared"):
        sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                "delay", "10ms", "rate", "20mbit"], check=True)
        jobs = [sp.Popen([sys.argv[1], "--ignored", "draft_one_udp", "--nocapture"],
                         env=dict(os.environ, SESSION_CASE=case), stdout=sp.PIPE,
                         stderr=sp.PIPE, text=True) for _ in range(2 if case == "shared" else 1)]
        for job in jobs:
            out, err = job.communicate(timeout=100)
            if job.returncode:
                raise RuntimeError(err + out)
            row, = [line for line in out.splitlines() if line.startswith("session ")]
            print(trial, row.removeprefix("session "), flush=True)

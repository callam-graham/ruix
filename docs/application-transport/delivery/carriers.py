"""Compare encrypted streams on isolated Linux loopback only."""
import os
import socket
import subprocess as sp
import sys
import tempfile

embedded = "--embedded" in sys.argv
if "isolated" not in sys.argv:
    sp.run(["cargo", "build", "--release", "--locked", "--bin", "compare",
            *(["--features", "smoltcp"] if embedded else [])], check=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated", *sys.argv[1:]])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
unit = "peak_bytes" if embedded else "peak_segments"
print("profile trial carrier records MiB/s", unit, "packets max_gap_ms stalls", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    profiles = [
        ("near", "delay 1ms"),
        ("remote", "delay 20ms rate 20mbit"),
        ("busy", "delay 20ms loss 0.5% rate 8mbit"),
        ("long", "delay 20ms rate 20mbit"),
    ]
    if "--loss" in sys.argv:
        if not embedded:
            sys.exit("--loss requires --embedded")
        profiles = [("drop", "delay 20ms rate 20mbit")]
    for profile, shape in profiles:
        modes = ["reno", "cubic"] if embedded else ["tcp", "paced", "baseline"]
        if "--immediate" in sys.argv and not embedded:
            modes = ["immediate"]
        for trial in range(3):
            for mode in modes:
                sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                        *shape.split()], check=True)
                env = dict(os.environ, TMPDIR=os.path.abspath(root), PIPELINE="8", CARRIER=mode)
                cmd = ["target/release/compare"]
                if profile == "drop":
                    cmd.append("loss")
                if profile == "long":
                    cmd.append("long")
                result = sp.check_output(cmd, env=env, text=True, timeout=100).split()
                if len(result) != 6 or int(result[0]) != (256 if profile == "long" else 32):
                    raise RuntimeError(result)
                print(profile, trial+1, mode, *result, flush=True)
            modes.append(modes.pop(0))

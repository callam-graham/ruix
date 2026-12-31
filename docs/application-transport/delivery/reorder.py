"""Compare supported smoltcp settings on the integrated TLS path."""
import os
import socket
import subprocess as sp
import sys
import tempfile

adaptive = "--adaptive" in sys.argv
pace = adaptive or "--pace" in sys.argv
long = pace or "--long" in sys.argv
modes = ("reno", "paced-reno") if pace else ("reno", "rx4") if long else ("reno", "cubic", "ack5", "half", "rx4")
if adaptive:
    modes = ("reno", "paced-reno", "adaptive")
if "isolated" not in sys.argv:
    sp.run(["cargo", "build", "--locked", "--release", "--no-default-features",
            "--features", "tls,smoltcp", "--bin", "compare"], check=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated", *sys.argv[1:]])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
print("path seed mode records MiB/s peak packets gap_ms stalls late_up late_down rejected_up rejected_down segments small bytes repeated first_ms" + (" peak_burst" if adaptive else ""), flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    env = dict(os.environ, WINDOW="8", TMPDIR=os.path.abspath(root), ORDER_STATS="1", TRACE="1")
    env.pop("COALESCE", None)
    env.pop("BURST_STATS", None)
    paths = ("clean", "shared", "reorder") if pace else ("clean", "reorder")
    if adaptive:
        env["BURST_STATS"] = "1"
        paths = ("fast", "slow", "reorder")
    for path in paths:
        rate, delay = {"fast": (100, 5), "slow": (10, 40)}.get(path, (20, 20))
        for seed in (41, 42, 43):
            for mode in modes:
                args = f"delay {delay}ms " + ("reorder 2% " if path == "reorder" else "")
                sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                        *args.split(), "rate", f"{rate}mbit", "seed", str(seed)], check=True)
                env.update(CARRIER=mode if mode in ("cubic", "paced-reno", "adaptive") else "reno",
                           WINDOW="4" if mode == "half" else "8")
                env.pop("RX4", None)
                if mode == "rx4":
                    env["RX4"] = "1"
                env.pop("ACK5", None)
                if mode == "ack5":
                    env["ACK5"] = "1"
                command = ["target/release/compare"] + (["long"] if long else [])
                jobs = [sp.Popen(command, env=env, text=True, stdout=sp.PIPE, stderr=sp.PIPE)
                        for _ in range(2 if path == "shared" else 1)]
                try:
                    for job in jobs:
                        out, err = job.communicate(timeout=100)
                        if job.returncode or len(err.split()) != 9 + adaptive or len(out.split()) != 6:
                            raise RuntimeError(err)
                        fields = err.split()
                        if adaptive:
                            fields.append(fields.pop(4))
                        print(path, seed, mode, *out.split(), *fields, flush=True)
                finally:
                    for job in jobs:
                        job.kill()
                        job.wait()

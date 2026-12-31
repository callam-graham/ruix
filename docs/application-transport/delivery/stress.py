"""Exercise both timer builds under changing delay, order and shared capacity."""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import tempfile

from timers import builds


def transfer(binary, root):
    env = dict(os.environ, TRACE="1", WINDOW="8", CARRIER="reno", TMPDIR=str(root))
    env.pop("COALESCE", None)
    result = sp.run([binary], env=env, text=True, capture_output=True, timeout=100)
    if result.returncode or len(result.stderr.split()) != 5 or len(result.stdout.split()) != 6:
        raise RuntimeError(result.stderr)
    return result.stdout.strip(), result.stderr.strip()


def run(root):
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("requires isolated loopback")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    print("case trial floor stream records MiB/s peak packets gap_ms stalls segments small bytes repeated first_ms", flush=True)
    with ThreadPoolExecutor(2) as pool:
        for case, shape in [
            ("jitter", "delay 25ms 5ms distribution normal rate 20mbit"),
            ("reorder", "delay 20ms reorder 2% rate 20mbit"),
            ("far", "delay 90ms rate 20mbit"),
            ("shared", "delay 20ms rate 8mbit"),
        ]:
            for trial in range(1, 4):
                for floor in ([1000, 200] if trial % 2 else [200, 1000]):
                    sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                            *shape.split()], check=True)
                    jobs = [pool.submit(transfer, root / str(floor), root)
                            for _ in range(2 if case == "shared" else 1)]
                    for i, job in enumerate(jobs):
                        print(case, trial, floor, i, *job.result(), flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        with tempfile.TemporaryDirectory(dir=".") as work:
            root = Path(work).resolve()
            builds(root)
            sp.run(["unshare", "-Urn", sys.executable, __file__, root], check=True)
    else:
        run(Path(sys.argv[1]))

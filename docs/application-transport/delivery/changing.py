"""Synchronized 4 MiB streams on a private netem link with rate changes."""
import os
import random
import socket
import subprocess as sp
import sys
import tempfile
import time

if sys.argv[1:] != ["isolated"]:
    sp.run(["cargo", "build", "--locked", "--release", "--no-default-features",
            "--features", "tls,smoltcp", "--bin", "compare"], check=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)


def shape(action, rate):
    sp.run(["tc", "qdisc", action, "dev", "lo", "root", "netem", "delay", "10ms",
            "rate", f"{rate}mbit"], check=True)


def trial(seed, modes, env):
    shape("replace", 40)
    jobs = []
    gate, release = os.pipe()
    try:
        for mode in modes:
            jobs.append(sp.Popen(["sh", "-c", "read go || exit 1; exec target/release/compare long"],
                                 stdin=gate, stdout=sp.PIPE, stderr=sp.PIPE, text=True,
                                 env=dict(env, CARRIER=mode)))
        start = time.monotonic()
        os.write(release, b"go\n" * len(jobs))
        changes = []
        for offset, rate in [(0.45, 8), (1.35, 40)]:
            time.sleep(max(0, start + offset - time.monotonic()))
            shape("change", rate)
            changes.append(round(1000 * (time.monotonic() - start)))
            if any(job.poll() is not None for job in jobs):
                raise RuntimeError("stream ended before rate change")
        for i, job in enumerate(jobs):
            out, err = job.communicate(timeout=95)
            fields = err.split()
            if job.returncode or len(fields) != 10 or len(out.split()) != 6:
                raise RuntimeError((out, err))
            print(seed, "+".join(modes), i, modes[i], *changes, *out.split(),
                  *fields[:5], fields[8], flush=True)
    finally:
        os.close(gate)
        os.close(release)
        for job in jobs:
            job.kill()
            job.wait()


print("seed pair index mode down_ms up_ms records MiB/s peak packets gap_ms stalls late_up late_down rejected_up rejected_down peak_burst repeated")
with tempfile.TemporaryDirectory(dir="target") as root:
    env = dict(os.environ, WINDOW="8", TMPDIR=os.path.abspath(root), ORDER_STATS="1",
               TRACE="1", BURST_STATS="1")
    for name in ("COALESCE", "ACK5", "RX4"):
        env.pop(name, None)
    for seed in (41, 42, 43):
        rng = random.Random(seed)
        runs = [["adaptive"], ["reno"], ["paced-reno"], ["adaptive", "adaptive"],
                ["adaptive", "reno"], ["adaptive", "paced-reno"]]
        rng.shuffle(runs)
        for modes in runs:
            rng.shuffle(modes)
            trial(seed, modes, env)

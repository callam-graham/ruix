"""One integrated TCP session per process, sharing one private netem link."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import tempfile
import time

os.chdir(Path(__file__).resolve().parent)
if len(sys.argv) == 1:
    if any(key.startswith("SMOLTCP_") for key in os.environ):
        sys.exit("remove smoltcp build overrides")
    out = sp.check_output(["cargo", "test", "--locked", "--release", "--no-run",
                           "--features", "integrated", "--message-format=json"], text=True)
    binary, = [m["executable"] for m in map(json.loads, out.splitlines())
               if m.get("executable") and m["profile"]["test"]]
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, str(Path(__file__).resolve()), binary])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)


def shape(rate, action="replace"):
    sp.run(["tc", "qdisc", action, "dev", "lo", "root", "netem",
            "delay", "10ms", "rate", f"{rate}mbit"], check=True)


print("case handshake_ms records MiB/s max_gap_ms gaps_250ms packets peak_KiB cpu_s", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for case in ("invalid", "stale", "retry", "flight", "reply", "steady", "loss", "changing", "shared"):
        shape(40 if case == "changing" else 20)
        env = dict(os.environ, TMPDIR=os.path.abspath(root), STREAM_CASE=case,
                   CARRIER="adaptive", WINDOW="8")
        for key in ("RX4", "COALESCE", "ACK5"):
            env.pop(key, None)
        jobs = []
        try:
            for _ in range(2 if case == "shared" else 1):
                jobs.append(sp.Popen([sys.argv[1], "--ignored", "integrated_stream", "--nocapture"],
                                     env=env, stdout=sp.PIPE, text=True))
            start = time.monotonic()
            if case == "changing":
                for offset, rate in [(0.7, 8), (2.3, 40)]:
                    time.sleep(max(0, start + offset - time.monotonic()))
                    shape(rate, "change")
                    if jobs[0].poll() is not None:
                        raise RuntimeError("stream ended before rate change")
            for job in jobs:
                while True:
                    pid, status, usage = os.wait4(job.pid, os.WNOHANG)
                    if pid:
                        break
                    if time.monotonic() - start > 100:
                        raise TimeoutError(case)
                    time.sleep(0.02)
                job.returncode = os.waitstatus_to_exitcode(status)
                output = job.stdout.read()
                if job.returncode:
                    raise RuntimeError(output)
                line, = [s for s in output.splitlines() if s.startswith("stream ")]
                print(line[7:], round(usage.ru_utime + usage.ru_stime, 3), flush=True)
        finally:
            for job in jobs:
                job.kill()
                job.wait()

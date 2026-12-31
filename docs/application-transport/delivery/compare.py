"""Run from this directory. Build both variants before isolating loopback."""
import os
from pathlib import Path
import socket
import statistics
import subprocess as sp
import sys
import tempfile

if len(sys.argv) == 1:
    for mode in ("tls", "noise"):
        sp.run(["cargo", "build", "--locked", "--release", "--bin", "compare",
                "--no-default-features", "--features", mode], check=True)
        dest = "target/release/" + mode
        sp.run(["strip", "-o", dest, "target/release/compare"], check=True)
        print(mode, Path(dest).stat().st_size, "stripped bytes", flush=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
sp.run(["tc", "qdisc", "add", "dev", "lo", "root", "netem", "delay", "1ms"], check=True)
print("mode case confirm_ms MiB/s packets UDP_bytes peak_KiB", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for case in ("clean", "loss"):
        rows = {"tls": [], "noise": []}
        for i in range(5):
            for mode in (["tls","noise"] if i%2 else ["noise","tls"]):
                with socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(0x800)) as cap:
                    cap.bind(("lo", 0x800))
                    proc = sp.Popen(["target/release/"+mode, case], stdout=sp.PIPE,
                                    env=dict(os.environ, TMPDIR=os.path.abspath(root)))
                    count = total = 0
                    cap.settimeout(0.05)
                    while True:
                        try:
                            p = cap.recv(65535)
                        except TimeoutError:
                            if proc.poll() is not None:
                                break
                            continue
                        if p[9] == 17:
                            if len(p)>1228 or int.from_bytes(p[6:8],"big") & 0x3fff:
                                raise RuntimeError("oversize or fragmented")
                            count += 1
                            total += len(p)-28
                    result = list(map(float, proc.stdout.read().split()))
                    if proc.wait() or result[2:4] != [count,total]:
                        raise RuntimeError((result,count,total))
                    rows[mode].append(result)
                    print(mode, case, *result, flush=True)
        for mode, data in rows.items():
            print("median",mode,case,*map(statistics.median,zip(*data)),flush=True)

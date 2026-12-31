"""Capture the isolated draft test. No access to external interfaces."""
import json
import os
import socket
import subprocess
import sys
import time
from pathlib import Path

os.chdir(Path(__file__).resolve().parent)
if len(sys.argv) == 1:
    build = subprocess.check_output([
        "cargo", "test", "--locked", "--release", "--features", "rust",
        "--no-run", "--message-format=json"], text=True)
    binary, = [m["executable"] for m in map(json.loads, build.splitlines())
               if m.get("executable") and m["profile"]["test"]]
    os.execvp("unshare", ["unshare", "-Urn", sys.executable,
                         str(Path(__file__).resolve()), binary])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("isolated loopback required")
subprocess.run(["ip", "link", "set", "lo", "up"], check=True)


def capture(case):
    with socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(0x800)) as monitor:
        monitor.bind(("lo", 0x800))
        result = subprocess.check_output(
            [sys.argv[1], "--ignored", "isolated_draft", "--nocapture"],
            env=dict(os.environ, DRAFT_CASE=case), text=True, timeout=10)
        if "1 passed" not in result:
            raise RuntimeError(result)
        time.sleep(0.08)
        monitor.setblocking(False)
        counts = [0, 0]
        sizes = [0, 0]
        before_finished = [0, 0]
        seen = set()
        while True:
            try:
                p = monitor.recv(65536)
            except BlockingIOError:
                break
            if p[9] != 17:
                raise RuntimeError("unexpected IPv4 protocol", p[9])
            offset = (p[0] & 15) * 4
            index = int.from_bytes(p[offset:offset+2], "big") - 41001
            body = p[offset+8:]
            if index not in (0, 1) or b"W"*32 in body:
                raise RuntimeError("unexpected source or visible test plaintext")
            counts[index] += 1
            sizes[index] += len(body)
            if case in ("clean","delay","reorder","loss"):
                number = int.from_bytes(body[34:42], "big")
                if number <= 3 and (index, number) not in seen:
                    seen.add((index,number))
                    before_finished[index] += len(body)
            if before_finished[1] > before_finished[0]:
                raise RuntimeError("reply budget exceeded")
        valid = case in ("clean", "delay", "reorder")
        expected = [20 if case == "reorder" else 19, 19] if valid else [2, 0]
        if case == "partial":
            expected = [1, 0]
        if case == "loss":
            expected = [17, 3]
        if counts != expected:
            raise RuntimeError(case, counts, sizes)
        timing = next((s for s in result.splitlines() if s.startswith("handshake_us=")), "")
        print(case, "client/server packets", counts, "bytes", sizes, timing)


for name in ("altered", "oversize", "partial", "replay", "revoked", "clean", "reorder", "loss", "delay"):
    if name == "delay":
        subprocess.run(["tc", "qdisc", "add", "dev", "lo", "root", "netem",
                        "delay", "10ms"], check=True)
    capture(name)

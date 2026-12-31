"""Exercise deterministic grant events in disposable Linux namespaces."""
import os
import socket
import subprocess as sp
import sys

import peers


def trial(binary, point):
    secret = os.urandom(32)
    jobs = []
    try:
        for role in ("server", "client"):
            job = sp.Popen([binary, "--ignored", "independent_peer", "--nocapture"],
                           stdin=sp.PIPE, stdout=sp.PIPE if role == "server" else sp.DEVNULL,
                           env=dict(os.environ, ROLE=role, SCENARIO="revoke-" + point))
            jobs.append(job)
            job.stdin.write(secret)
            job.stdin.close()
            if role == "server":
                assert any(line.strip() == b"bound" for line in job.stdout)
        server = jobs[0]
        assert server.wait(timeout=8) == 0
        lines = server.stdout.read().decode().splitlines()
        event, = [s for s in lines if s.startswith("revoked ")]
        assert event.split()[1] == point and "retired" in lines, lines
        assert not any(s.startswith("served ") for s in lines)
        if point in ("admitted", "kem", "handshake"):
            assert event.split()[2] == "0"
        print(event, flush=True)
    finally:
        for job in jobs:
            if job.poll() is None:
                job.kill()
            job.wait()


if len(sys.argv) == 1:
    sp.run(["unshare", "-Urn", sys.executable, __file__, peers.build_peer()], check=True, timeout=90)
else:
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("isolated loopback required")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    for stage in ("admitted", "kem", "handshake", "confirmed", "traffic", "dispatch",
                  "request_ack", "seal", "data", "retry", "close", "final_ack", "linger"):
        trial(sys.argv[1], stage)

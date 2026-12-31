"""Repeat identical runs of consecutive erasures against both recovery modes."""
import os
import socket
import subprocess as sp
import sys

import peers

if len(sys.argv) == 1:
    binary = peers.build_peer()
    sp.run(["unshare", "-Urn", sys.executable, __file__, binary], check=True, timeout=120)
else:
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("isolated loopback required")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    print("trial recovery case records seconds MiB/s gap_ms phases min_window "
          "max_rtt_ms probes retries", flush=True)
    os.environ["PEERS_CONTROLLER"] = "adaptive"
    for trial in range(1, 4):
        for size in (1, 4, 8):
            for mode in (("head", "selective", "bounded") if trial % 2 else ("bounded", "selective", "head")):
                os.environ["PEERS_RECOVERY"] = mode
                result = peers.trial(sys.argv[1], f"burst{size}")
                assert int(result.split()[-1]) >= size
                print(trial, mode, result, flush=True)

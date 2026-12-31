"""Run from the repository root. Build outside a new Linux network namespace."""
import json
import os
import socket
import subprocess
import sys
import time

if len(sys.argv) == 1:
    build = subprocess.check_output([
        "cargo", "test", "--locked", "-p", "ruix-connect", "--features",
        "private-tls", "--lib", "--no-run", "--message-format=json",
    ], text=True)
    binary, = [msg["executable"] for msg in map(json.loads, build.splitlines())
               if msg.get("executable") and msg["target"]["name"] == "ruix_connect"]
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, binary])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires an isolated loopback network namespace")


def capture(version, case):
    # AF_PACKET with a specific EtherType sees the received loopback copy.
    eth = 0x0800 if version == 4 else 0x86DD
    with socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(eth)) as monitor:
        monitor.bind(("lo", eth))
        if case == "closed":
            family, host = (socket.AF_INET, "127.0.0.1") if version == 4 else (socket.AF_INET6, "::1")
            with socket.socket(family, socket.SOCK_DGRAM) as control:
                control.bind((host, 41001))
                control.sendto(b"x", (host, 41002))
        else:
            result = subprocess.check_output(
                [sys.argv[1], "--ignored", "isolated_udp"],
                env=dict(os.environ, RUIX_LAB_IP=str(version), RUIX_LAB_CASE=case),
                text=True, timeout=15)
            if "1 passed" not in result:
                raise RuntimeError(result)
        time.sleep(0.1)
        monitor.setblocking(False)
        sent, replies, icmp, extra = [], [], 0, 0
        while True:
            try:
                p = monitor.recv(65536)
            except BlockingIOError:
                break
            if version == 4:
                proto, offset = p[9], (p[0] & 15) * 4
                later = int.from_bytes(p[6:8], "big") & 0x1FFF
            else:
                proto, offset, later = p[6], 40, 0
                if proto == 44:
                    proto, offset = p[40], 48
                    later = int.from_bytes(p[42:44], "big") >> 3
            if proto in (1, 58):
                icmp += 1
            elif later:
                extra += 1
            elif proto == 17:
                port = int.from_bytes(p[offset:offset+2], "big")
                size = int.from_bytes(p[offset+4:offset+6], "big") - 8
                {41001: sent, 41002: replies}[port].append(size)
            else:
                raise RuntimeError(("unexpected protocol", proto))
        print(version, case, sent, replies, icmp, extra, flush=True)
        if not sent or bool(replies) != (case == "valid") or icmp != int(case == "closed"):
            raise RuntimeError("unexpected capture")
        if case != "valid" and len(sent) != 1:
            raise RuntimeError("unexpected follow-up")


for mtu in (65536, 1500, 1280):
    subprocess.run(["ip", "link", "set", "lo", "mtu", str(mtu), "up"], check=True)
    print("MTU", mtu, "IP case client_payloads server_payloads ICMP noninitial_fragments")
    for ip in (4, 6):
        for name in ("closed", "empty", "short", "oversize", "unknown", "bad-tag",
                     "altered", "replay", "revoked", "valid"):
            capture(ip, name)

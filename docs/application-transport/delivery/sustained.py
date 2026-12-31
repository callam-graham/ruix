"""Linux-only matched application transfers. All interfaces die with their namespaces."""
import os
import socket
import subprocess as sp
import sys
import tempfile
from contextlib import contextmanager


def run(*args, data=None):
    return sp.check_output(args, input=data)


@contextmanager
def peers(port):
    # The UDP sockets stay in the birth namespace, so both directions cross netem.
    with open("/proc/self/ns/net", "rb") as outer:
        keys = [run("wg", "genkey") for _ in range(2)]
        public = [run("wg", "pubkey", data=k).strip() for k in keys]
        shared = run("wg", "genpsk")
        sockets = []
        try:
            for i in range(2):
                name = f"wg{i}"
                run("ip", "link", "add", name, "type", "wireguard")
                run("wg", "set", name, "private-key", "/dev/stdin",
                    "listen-port", str(port+i), data=keys[i])
                run("wg", "set", name, "peer", public[1-i], "preshared-key", "/dev/stdin",
                    "allowed-ips", f"192.0.2.{2-i}/32", "endpoint", f"127.0.0.1:{port+1-i}", data=shared)
                os.unshare(os.CLONE_NEWNET)
                with open("/proc/self/ns/net", "rb") as inner:
                    with sp.Popen(["sleep", "120"]) as holder:
                        try:
                            os.setns(outer.fileno())
                            run("ip", "link", "set", name, "netns", str(holder.pid))
                            os.setns(inner.fileno())
                            run("ip", "addr", "add", f"192.0.2.{1+i}/30", "dev", name)
                            run("ip", "link", "set", name, "mtu", "1136", "up")
                            sock = socket.socket()
                            sockets.append(sock)
                            sock.bind((f"192.0.2.{1+i}", 0))
                        finally:
                            holder.terminate()
                os.setns(outer.fileno())
            client, listener = sockets
            # Both endpoints alternate on one thread. Leave space for the
            # complete eight-record burst even during a recovery pause.
            for sock in sockets:
                for opt in [socket.SO_SNDBUF, socket.SO_RCVBUF]:
                    sock.setsockopt(socket.SOL_SOCKET, opt, 512*1024)
            listener.listen(1)
            client.settimeout(12)
            client.connect(listener.getsockname())
            client.settimeout(None)
            with listener.accept()[0] as server:
                yield client, server
        finally:
            os.setns(outer.fileno())
            for sock in sockets:
                sock.close()


if len(sys.argv) == 1:
    run("cargo", "build", "--locked", "--release", "--bin", "compare", "--features", "smoltcp")
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])
if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
run("ip", "link", "set", "lo", "mtu", "1280", "up")
print("path trial mode records MiB/s peak_bytes packets gap_ms stalls", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for path, shape in [("clean", "delay 20ms rate 20mbit"),
                        ("loss", "delay 20ms loss 0.5% rate 8mbit")]:
        modes = ["wg", "reno8", "reno4", "reno2"]
        for trial in range(1, 4):
            for mode in modes:
                if os.getenv("TRIAL", str(trial)) != str(trial):
                    continue
                if os.getenv("PROFILE", path) != path or mode not in os.getenv("MODES", mode).split(","):
                    continue
                run("tc", "qdisc", "replace", "dev", "lo", "root", "netem", *shape.split())
                env = dict(os.environ, TMPDIR=os.path.abspath(root), PIPELINE="8")
                cmd = ["target/release/compare", "long"]
                if mode == "wg":
                    with peers(21000 + 10 * trial + (2 if path == "loss" else 0)) as (client, server):
                        env.update(CARRIER="tcp", WG_PAIR="1")
                        proc = sp.run(cmd, env=env, stdin=client, stdout=server, stderr=sp.PIPE,
                                        text=True, timeout=100)
                        if proc.returncode:
                            raise RuntimeError(proc.stderr)
                        result = proc.stderr
                else:
                    env.update(CARRIER="reno", WINDOW=mode[-1])
                    result = sp.check_output(cmd, env=env, text=True, timeout=100)
                if len(result.split()) != 6 or not result.startswith("256 "):
                    raise RuntimeError(result)
                print(path, trial, mode, result.strip(), flush=True)
            modes.append(modes.pop(0))

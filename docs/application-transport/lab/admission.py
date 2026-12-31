"""OpenVPN admission control. Run only in a fresh network namespace."""
import os
from pathlib import Path
import select
import socket
import subprocess
import tempfile
import time

vpn = os.environ["OPENVPN"]


def trial(name, key, group="X25519MLKEM768", denied=False):
    common = [vpn, "--dev", "tun", "--proto", "udp4", "--local", "127.0.0.1",
              "--tls-version-min", "1.3", "--tls-groups", group,
              "--ca", "cert", "--cert", "cert", "--key", "private", "--verb", "4"]
    server = common + ["--port", "34101", "--server", "10.92.0.0", "255.255.255.0",
                       "--topology", "subnet", "--tls-crypt-v2", "issuer", "force-cookie"]
    if denied:
        server += ["--script-security", "2", "--tls-crypt-v2-verify", "/bin/false"]
    client = common + ["--lport", "34102", "--client", "--remote", "127.0.0.1", "34103",
                       "--ifconfig-noexec", "--route-noexec"]
    if key:
        client += ["--tls-crypt-v2", key]
    procs = []
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as relay:
        relay.bind(("127.0.0.1", 34103))
        logs = [Path(name + suffix) for suffix in (".server", ".client")]
        try:
            for args, log in zip((server, client), logs):
                procs.append(subprocess.Popen(args + ["--log", str(log)]))
                if len(procs) == 1:
                    time.sleep(.3)
                    assert "Initialization Sequence Completed" in log.read_text()
            sent = replies = 0
            end = time.monotonic() + 3
            while time.monotonic() < end:
                if not select.select([relay], [], [], .1)[0]:
                    continue
                data, (_, port) = relay.recvfrom(65535)
                assert port in (34101, 34102)
                if port == 34101:
                    replies += 1
                    dest = 34102
                else:
                    sent += 1
                    dest = 34101
                relay.sendto(data, ("127.0.0.1", dest))
            assert sent and all(p.poll() is None for p in procs)
            connected = "Initialization Sequence Completed" in logs[1].read_text()
            server_log = logs[0].read_text()
            print(name, "client datagrams", sent, "server datagrams", replies,
                  "connected", connected)
            if denied:
                assert not connected and "TLS CRYPT V2 VERIFY SCRIPT ERROR" in server_log
            elif key == "issuer.key":
                assert connected and replies and f"key agreement: {group}" in server_log
            else:
                assert not connected and replies == 0
        finally:
            for p in procs:
                p.terminate()
                p.wait(timeout=5)


if __name__ == "__main__":
    if socket.if_nameindex() != [(1, "lo")]:
        raise SystemExit("Requires isolated loopback")
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ed25519", "-nodes",
                        "-keyout", "private", "-out", "cert", "-subj", "/CN=lab"], check=True)
        for issuer in ("issuer", "other"):
            subprocess.run([vpn, "--genkey", "tls-crypt-v2-server", issuer], check=True)
            subprocess.run([vpn, "--tls-crypt-v2", issuer, "--genkey",
                            "tls-crypt-v2-client", issuer + ".key"], check=True)
        trial("valid", "issuer.key")
        trial("foreign", "other.key")
        trial("absent", None)
        trial("denied", "issuer.key", denied=True)
        trial("pure", "issuer.key", group="MLKEM768")

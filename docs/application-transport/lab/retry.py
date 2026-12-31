"""Discard exactly one datagram in our own loopback DTLS control."""
import select
import socket
import subprocess
import time


def trial(drop):
    opts = ["-dtls1_3", "-psk", "ab" * 32, "-groups", "MLKEM768",
            "-ciphersuites", "TLS_CHACHA20_POLY1305_SHA256", "-brief"]
    addr = ("127.0.0.1", 37120)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as relay:
        relay.bind(("127.0.0.1", 0))
        server = subprocess.Popen(
            ["openssl", "s_server", "-accept", "127.0.0.1:37120", "-nocert",
             "-naccept", "1", *opts], stdin=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            time.sleep(.2)
            assert server.poll() is None
            start = time.monotonic()
            client = subprocess.Popen(
                ["openssl", "s_client", "-connect", f"127.0.0.1:{relay.getsockname()[1]}",
                 *opts], stdin=subprocess.PIPE, stderr=subprocess.PIPE, stdout=subprocess.PIPE)
            try:
                # A local application response proves the handshake completed.
                server.stdin.write(b"ready\n")
                server.stdin.flush()
                peer = None
                counts = {"client": 0, "server": 0}
                while time.monotonic() - start < 12:
                    ready = select.select([relay, client.stdout], [], [], .1)[0]
                    if client.stdout in ready:
                        assert client.stdout.readline() == b"ready\n"
                        print(drop, counts, round(1000 * (time.monotonic() - start)), "ms")
                        return
                    if relay in ready:
                        payload, source = relay.recvfrom(65535)
                        direction = "server" if source == addr else "client"
                        if direction == "client":
                            peer = source
                        counts[direction] += 1
                        if direction != drop or counts[direction] > 1:
                            relay.sendto(payload, peer if direction == "server" else addr)
                raise TimeoutError(drop)
            finally:
                client.terminate()
                client.wait(timeout=3)
        finally:
            server.terminate()
            server.wait(timeout=3)


if __name__ == "__main__":
    if socket.if_nameindex() != [(1, "lo")]:
        raise SystemExit("Use a private loopback network namespace")
    for which in ("none", "client", "server"):
        trial(which)

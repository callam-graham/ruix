"""Local OpenSSL interoperability control. Only disposable test keys."""
import re
import socket
import subprocess
import time


def trial(group, credential, suite):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        address = "127.0.0.1:" + str(sock.getsockname()[1])
    common = ["-dtls1_3", "-ciphersuites", suite]
    if group == "PSK-only":
        common.extend(["-allow_no_dhe_kex", "-prefer_no_dhe_kex"])
    else:
        common.extend(["-groups", group])
    key = ["-psk", "ab" * 32]
    client_key = {"matching": key, "absent": [], "different": ["-psk", "cd" * 32]}[credential]
    server = subprocess.Popen(
        ["openssl", "s_server", "-accept", address, "-nocert", "-naccept", "1",
         "-brief", *key, *common], stdin=subprocess.DEVNULL, stderr=subprocess.PIPE,
    )
    trace = ""
    try:
        time.sleep(0.2)
        client = subprocess.run(
            ["openssl", "s_client", "-connect", address, "-trace", *common,
             *client_key],
            input="", text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            timeout=5,
        )
        trace = client.stdout + client.stderr
        final = trace.rsplit("    ServerHello,", 1)[-1].split("Received TLS Record", 1)[0]
        established = "Reused, TLSv1.3" in trace and client.returncode == 0
        replies = trace.count("Received TLS Record")
        print(group, credential, "received records", replies, "PSK session", established)
        if credential == "matching":
            assert established and "DTLS 1.3" in final
            assert trace.count("Finished, Length=") >= 2 and f"Cipher is {suite}" in trace
            if group == "PSK-only":
                assert "extension_type=key_share(51)" not in final
            else:
                assert f"NamedGroup: {group} " in final
                shares = re.findall(r"key_exchange:\s+\(len=(\d+)\): ([A-F0-9]+)", trace)
                first, last = shares[0], shares[-1]
                sizes = (1184, 1088) if group == "MLKEM768" else (1216, 1120)
                assert (int(first[0]), int(last[0])) == sizes
                assert all(len(data) == 2 * int(size) for size, data in (first, last))
            assert "extension_type=psk(41), length=2" in final
            if group != "PSK-only":
                return first[1], last[1]
        else:
            assert replies and "ServerHello," not in trace and client.returncode != 0
    finally:
        server.terminate()
        _, err = server.communicate()
        if "Received TLS Record" not in trace:
            print(err.decode())


if __name__ == "__main__":
    subprocess.run(["openssl", "version"], check=True)
    for suite in ("TLS_AES_128_GCM_SHA256", "TLS_CHACHA20_POLY1305_SHA256"):
        print(suite)
        for name in ("PSK-only", "MLKEM768", "X25519MLKEM768"):
            first_run = trial(name, "matching", suite)
            if name != "PSK-only":
                second_run = trial(name, "matching", suite)
                assert all(a != b for a, b in zip(first_run, second_run))
                print("Client and server shares changed after restarting both processes")
            for credential in ("absent", "different"):
                trial(name, credential, suite)

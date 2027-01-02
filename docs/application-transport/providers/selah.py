"""Private, disposable two-installation Selah pilot. SSH is the witness transport."""
import argparse
from contextlib import ExitStack
import hashlib
import ipaddress
import os
from pathlib import Path
import re
import secrets
import select
import shutil
import subprocess as sp
import tarfile
import tempfile
import time

HERE = Path(__file__).resolve().parent
TARGET = HERE.parents[2] / "target"
PREFIX = "handshake::freshness::authority::two_host::pilot::"


def role(name):
    return ["--ignored", "--exact", PREFIX + name, "--nocapture"]


def expect(stream, prefix, timeout=15):
    deadline = time.monotonic() + timeout
    while select.select([stream], [], [], max(0, deadline - time.monotonic()))[0]:
        raw = stream.readline(1024)
        if not raw:
            break
        line = raw.decode().strip()
        if line.startswith(prefix):
            return line[len(prefix):]
        if line and line != "running 1 test":
            raise RuntimeError(line)
    raise RuntimeError(f"missing {prefix}")


def send(proc, command):
    proc.stdin.write((command + "\n").encode())
    proc.stdin.flush()


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=4)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait()


def pilot(args, root, remote, stack):
    def ssh(command, **kwargs):
        return sp.run([args.ssh, command], check=True, **kwargs)

    def start(cmd, **kwargs):
        proc = sp.Popen(cmd, bufsize=0, **kwargs)
        stack.callback(stop, proc)
        return proc

    local, _, host, _ = ssh('echo "$SSH_CONNECTION"', stdout=sp.PIPE).stdout.decode().split()
    for ip in (local, host):
        if not ipaddress.IPv4Address(ip).is_private:
            raise ValueError("private LAN required")
    sp.run(["bash", "lab-build.sh", root], check=True, cwd=HERE)
    probe = root / "probe"
    ledger = root / "ledger"
    gateway = root / "gateway"
    for d in [ledger, gateway, root / "phone", root / "laptop"]:
        d.mkdir(mode=0o700)
    listed = sp.check_output([probe, "--ignored", "--list"]).decode().splitlines()
    for name in ("provision", "media::enroll", "media::recovered", "peer::client",
                 "peer::gateway", "witness", "stranded"):
        if PREFIX + name + ": test" not in listed:
            raise RuntimeError("missing pilot role " + name)
    sp.run([probe, *role("provision")], cwd=gateway, check=True)
    for index, name in enumerate(("phone", "laptop"), 1):
        shutil.copy(gateway / name, root / name / name)
        (gateway / f"head{index}").rename(ledger / f"head{index}")
    (root / "admin").write_text(secrets.token_hex(32))
    media = secrets.token_bytes(8192)
    digest = hashlib.sha256(media).hexdigest()
    (root / "sample").write_bytes(media)
    # Only disposable test material is sent. No local authority files.
    with (root / "bundle").open("wb") as f, tarfile.open(fileobj=f, mode="w") as tar:
        for file in ["probe", "admin", "gateway", "sample"]:
            tar.add(root / file, file)
        tar.add(args.server, "server")
        tar.add(args.ca, "ca.pem")
    with (root / "bundle").open("rb") as f:
        ssh(f"""set -eu
cd {remote}
tar -xf -
echo '{hashlib.file_digest(probe.open("rb"), "sha256").hexdigest()}  probe' | sha256sum -c -
echo '{hashlib.file_digest(args.server.open("rb"), "sha256").hexdigest()}  server' | sha256sum -c -
mkdir app library setup
mv sample 'library/Connect (2026).mkv'
mv admin setup/
chmod 555 server probe
chmod 444 ca.pem
chmod 711 .
chmod 750 app library
chmod 700 gateway setup
chmod 600 setup/admin gateway/phone gateway/laptop
chown 65532:65533 app
chown -R 65532:65532 setup library
chown -R 65533:65533 gateway
""", stdin=f)

    def run_as(uid, command):
        return f"timeout 240 chroot --userspec={uid}:{uid} --groups={uid} / /bin/sh -c 'cd {remote} && {command}'"

    def start_backend():
        backend = start([args.ssh, run_as(65532, """export SSL_CERT_FILE=$PWD/ca.pem
rm -f app/selah.sock
./server --offline --data app/db --listen unix:$PWD/app/selah.sock --admin-password-file setup/admin --library movies=$PWD/library >setup/server.log 2>&1 &
pid=$!
trap "kill $pid 2>/dev/null || true" EXIT
while ! test -S app/selah.sock; do kill -0 $pid || { tail -5 setup/server.log >&2; exit 1; }; sleep 1; done
echo READY
read finish
kill $pid
wait $pid
trap - EXIT""")], stdin=sp.PIPE, stdout=sp.PIPE)
        expect(backend.stdout, "READY", 30)
        return backend

    def stop_backend():
        send(backend, "quit")
        if backend.wait(timeout=15):
            raise RuntimeError("Selah shutdown failed")

    backend = start_backend()
    ssh(run_as(65532, "cd setup && exec ../probe " + " ".join(role("media::enroll"))))
    ssh(f"""set -eu
cd {remote}
rm setup/admin
mv setup/item setup/token gateway/
chown 65533:65533 gateway/item gateway/token
""")
    (root / "bundle").unlink()
    (root / "admin").unlink()
    shutil.rmtree(gateway)
    print("Selah indexed the sample and provisioned a non-admin account", flush=True)
    clients = []
    addresses = []
    for i, name in enumerate(("phone", "laptop")):
        client = start([probe, *role("peer::client")], cwd=root / name,
                       env=dict(os.environ, PILOT_BIND=local, PILOT_INDEX=str(i)),
                       stdin=sp.PIPE, stdout=sp.PIPE)
        clients.append(client)
        addresses.append(expect(client.stdout, "P1 BOUND "))
        if str(ipaddress.IPv4Address(addresses[-1].split(":")[0])) != local or not re.fullmatch(r"[0-9.]+:[0-9]+", addresses[-1]):
            raise ValueError("client endpoint")

    def launch(owner):
        cmd = (f"cd gateway && export PILOT_OWNER={owner} PILOT_BIND={host} "
               f"PILOT_CLIENT0={addresses[0]} PILOT_CLIENT1={addresses[1]} && exec ../probe "
               + " ".join(role("peer::gateway")))
        # Keep a spare read end for each libtest footer until both roles exit.
        reader, writer = os.pipe()
        stack.callback(os.close, reader)
        gw = start([args.ssh, run_as(65533, cmd)], stdin=reader, stdout=sp.PIPE, stderr=sp.PIPE)
        witness = start([probe, *role("witness")], cwd=ledger,
                        env=dict(os.environ, PILOT_OWNER=str(owner)), stdin=gw.stdout,
                        stdout=writer, stderr=sp.PIPE)
        os.close(writer)
        endpoints = [expect(gw.stderr, f"BOUND {i} ") for i in range(2)]
        for i, client in enumerate(clients):
            send(client, "connect " + endpoints[i])
            expect(client.stdout, "P1 CONNECTED")
        (ledger / "armed").touch(exist_ok=False)
        for client in clients:
            expect(client.stdout, "P1 READY")
        (ledger / "armed").unlink()
        return gw, witness, endpoints

    def finish():
        (ledger / "stop").touch(exist_ok=False)
        for proc in (gw, witness):
            if proc.wait(timeout=10):
                raise RuntimeError(proc.stderr.read(512))
        gw.stdout.close()
        (ledger / "stop").unlink()

    def request(i, op="fetch", result=None):
        send(clients[i], f"{op} {endpoints[i]}")
        actual = expect(clients[i].stdout, "P1 ")
        if actual != (result or "MEDIA " + digest):
            for proc in (gw,witness):
                if select.select([proc.stderr],[],[],0.2)[0]: print(os.read(proc.stderr.fileno(),2048))
            raise RuntimeError(f"{op}: {actual}")
        print(f"client {i} {op} {actual.split()[0]}", flush=True)

    gw, witness, endpoints = launch(1)
    request(0)
    request(1)
    request(0, "wrong", "STOPPED 0")
    expect(gw.stderr, "INVALID-SERVICE")
    finish()
    stop_backend()
    backend = start_backend()
    ssh(run_as(65533, "cd gateway && exec ../probe " + " ".join(role("media::recovered"))))
    gw, witness, endpoints = launch(2)
    request(0, "replay", "SILENT")
    expect(witness.stderr, "REPLAY")
    request(0, "pause", "PAUSED")
    (ledger / "retire").touch(exist_ok=False)
    send(clients[0], "continue")
    expect(witness.stderr, "RETIRED")
    if expect(clients[0].stdout, "P1 ") != "STOPPED 4":
        raise RuntimeError("delivery after retirement")
    print("phone stream stopped after four ranges, retirement acknowledged", flush=True)
    request(1)
    finish()
    ssh(f"test ! -e {remote}/gateway/phone")
    gw, witness, endpoints = launch(3)
    request(0, "fetch", "DENIED")
    expect(gw.stderr, "RETIRED-GRANT")
    request(1)
    request(1, "pause", "PAUSED")
    witness.kill()
    witness.wait(timeout=5)
    send(clients[1], "continue")
    expect(gw.stderr, "WITNESS-OFFLINE")
    if gw.wait(timeout=10) != 78 or expect(clients[1].stdout, "P1 ") != "STOPPED 4":
        raise RuntimeError("witness failure did not stop gateway and client")
    gw.stdout.close()
    sp.run([probe, *role("stranded")], cwd=ledger, check=True,
           env=dict(os.environ, PILOT_OWNER="3"))
    for client in clients:
        client.stdin.close()
        if client.wait(timeout=5):
            raise RuntimeError("client failed")
    stop_backend()
    print("SELAH-PASSED")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ssh")
    parser.add_argument("hostname")
    parser.add_argument("server", type=Path)
    parser.add_argument("--ca", type=Path, default=Path("/etc/ssl/certs/ca-certificates.crt"))
    args = parser.parse_args()
    os.umask(0o077)
    TARGET.mkdir(exist_ok=True)
    if sp.check_output([args.ssh, "cat /etc/hostname"]).decode().strip() != args.hostname:
        raise RuntimeError("unexpected target")
    remote = sp.check_output([args.ssh, "mktemp -d /tmp/connect-pilot.XXXXXXXX"]).decode().strip()
    if not re.fullmatch(r"/tmp/connect-pilot\.[a-zA-Z0-9]{8}", remote):
        raise ValueError("unexpected directory")
    try:
        with tempfile.TemporaryDirectory(dir=TARGET) as tmp, ExitStack() as stack:
            pilot(args, Path(tmp), remote, stack)
    finally:
        sp.run([args.ssh, f"rm -rf -- {remote}"], check=True)

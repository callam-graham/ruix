"""In-memory RFC 8613 lifecycle control. Temporary synthetic credentials only."""
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
from tempfile import TemporaryDirectory

from aiocoap import CON, CONTENT, GET, Message
from aiocoap.oscore import (
    FilesystemSecurityContext as Context,
    ProtectionInvalid,
    ReplayError,
    ReplayErrorWithEcho,
)


def deliver(msg):
    msg.mtype = CON
    msg.mid = 1
    return Message.decode(msg.encode())


def request():
    return Message(code=GET, uri="coap://localhost/library")


def setup(path, sender, recipient, key):
    path.mkdir(mode=0o700)
    config = {"algorithm": "ChaCha20/Poly1305", "secret_hex": key,
              "sender-id_hex": sender, "recipient-id_hex": recipient}
    (path / "secret.json").write_text(json.dumps(config))
    return Context(str(path))


def abrupt_exit(root):
    # Independent disposable contexts. Skip clean shutdown in this child only.
    key = secrets.token_hex(32)
    client = setup(root / "sender", "01", "02", key)
    server = setup(root / "receiver", "02", "01", key)
    outer, _ = client.protect(request())
    server.unprotect(deliver(outer))
    os._exit(0)


def run(root):
    key = secrets.token_hex(32)
    client = setup(root / "client", "01", "02", key)
    server = setup(root / "server", "02", "01", key)
    other = setup(root / "other", "02", "01", secrets.token_hex(32))
    outer, cid = client.protect(request())
    try:
        other.unprotect(deliver(outer))
    except ProtectionInvalid:
        print("Different installation secret rejected")
    else:
        raise AssertionError("unexpected delivery")
    inner, sid = server.unprotect(deliver(outer))
    assert inner.opt.uri_path == ("library",)
    reply, _ = server.protect(Message(code=CONTENT, payload=b"ok"), sid)
    assert client.unprotect(deliver(reply), cid)[0].payload == b"ok"
    for phase in ("live", "reopened"):
        if phase == "reopened":
            server._destroy()  # Explicit clean shutdown in aiocoap 0.4.18.
            server = Context(str(root / "server"))
        try:
            server.unprotect(deliver(outer))
        except ReplayError:
            print(phase, "duplicate rejected")
        else:
            raise AssertionError("duplicate delivered")
    for ctx in (client, server, other):
        ctx._destroy()

    subprocess.run([sys.executable, str(Path(__file__).resolve()), "child"],
                   cwd=root, check=True)
    sender = Context(str(root / "sender"))
    receiver = Context(str(root / "receiver"))
    assert sender.sender_sequence_number > 0
    print("Sequence after abrupt exit", sender.sender_sequence_number)
    outer, cid = sender.protect(request())
    try:
        receiver.unprotect(deliver(outer))
    except ReplayErrorWithEcho as challenge:
        echo = sender.unprotect(deliver(challenge.to_message()), cid)[0].opt.echo
        assert echo
    else:
        raise AssertionError("expected freshness check")
    retry = request()
    retry.opt.echo = echo
    accepted, _ = receiver.unprotect(deliver(sender.protect(retry)[0]))
    assert accepted.opt.uri_path == ("library",)
    print("Freshness challenge completed after process exit")
    sender._destroy()
    receiver._destroy()


if __name__ == "__main__":
    if sys.argv[1:] == ["child"]:
        abrupt_exit(Path.cwd())
    with TemporaryDirectory() as directory:
        run(Path(directory))

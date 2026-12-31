"""Policy model only. SQLite contains grant revisions and epoch numbers, no keys."""
from pathlib import Path
import os
import sqlite3
import multiprocessing
import tempfile


def initialize(path, revision, epoch):
    db = sqlite3.connect(path)
    with db:
        db.execute("CREATE TABLE state(revision INTEGER, epoch INTEGER)")
        db.execute("INSERT INTO state VALUES(?, ?)", (revision, epoch))
    db.close()


def change(path, revision, epoch, crash=None):
    db = sqlite3.connect(path)
    db.execute("UPDATE state SET revision=?, epoch=?", (revision, epoch))
    if crash == "before":
        os._exit(17)
    db.commit()
    if crash == "after":
        os._exit(18)
    db.close()


def read(path):
    db = sqlite3.connect(path)
    row = db.execute("SELECT revision, epoch FROM state").fetchone()
    db.close()
    return row


def eligible(client, server, authority):
    # Assumption: an independently current authority knows the required
    # revision and, for stateful designs, the last completed epoch.
    return authority is not None and client == server == authority


def run(root):
    client, server = root / "client.db", root / "server.db"
    for path in (client, server):
        initialize(path, 1, 0)
    snapshot = server.read_bytes()
    for phase, status, epoch in [("before", 17, 0), ("after", 18, 1)]:
        child = multiprocessing.get_context("spawn").Process(
            target=change, args=(client, 1, 1, phase)
        )
        child.start()
        child.join()
        assert child.exitcode == status and read(client) == (1, epoch)
        print("Crash", phase, "client commit:", read(client), "server:", read(server))
    assert not eligible(read(client), read(server), (1, 0))
    assert not eligible(read(client), read(server), (1, 1))
    change(server, 1, 1)
    assert eligible(read(client), read(server), (1, 1))
    # A ruix generation switch leaves both databases in place. A volume
    # restore can replace either or both. The saved image predates epoch 1.
    server.write_bytes(snapshot)
    assert not eligible(read(client), read(server), (1, 1))
    client.write_bytes(snapshot)
    assert read(client) == read(server)
    assert not eligible(read(client), read(server), (1, 1))
    print("Both restored: peers agree but are stale against current epoch")

    for stateful in [False, True]:
        epoch = 1 if stateful else 0
        current = (1, epoch)
        for path in (client, server):
            change(path, *current)
        assert eligible(read(client), read(server), current)
        for path in (client, server):
            path.write_bytes(snapshot)
        assert eligible(read(client), read(server), current) == (not stateful)
        assert not eligible(read(client), read(server), None)
        assert not eligible(read(client), read(server), (2, epoch))
        print("Stateful" if stateful else "Ephemeral",
              "missing authority and superseded grant blocked")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))

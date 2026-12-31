"""Isolated Draft 1 peers. The parent supplies a fresh fixture credential via stdin."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import threading

os.chdir(Path(__file__).resolve().parent)


def shape(rate, operation="change"):
    sp.run(["tc", "qdisc", operation, "dev", "lo", "root", "netem", "limit", "160",
            "delay", "10ms", "rate", f"{rate}mbit"], check=True)


CONTINUOUS = os.getenv("PEERS_CONTINUOUS") == "1"


LONG = "PEERS_LONG" in os.environ
SECONDS = 10 if LONG else 5
START = int(os.environ["PEERS_LONG"]) * 64 if LONG else 64


class Competitor:
    def __init__(self):
        self.done = threading.Event()
        self.received = 0
        self.timer = threading.Timer(SECONDS, self.finish)
        self.records = START

    def finish(self):
        self.totals = self.records - START, self.received
        self.done.set()

    def connect(self):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
            self.tx = socket.create_connection(listener.getsockname())
            self.rx, _ = listener.accept()
        self.threads = [threading.Thread(target=f) for f in (self.send, self.receive)]

    def send(self):
        with self.tx:
            data = bytes(16384)
            while not self.done.is_set():
                self.tx.sendall(data)

    def receive(self):
        with self.rx:
            while buf := self.rx.recv(65536):
                self.received += len(buf)

    def start(self):
        if not CONTINUOUS:
            self.timer.start()
        for thread in self.threads:
            thread.start()

    def stop(self):
        self.timer.cancel()
        self.done.set()
        for thread in self.threads:
            thread.join()


def trial(binary, case, *, split=None, impair=None, flows=1):
    if split is None:
        shape(20, "replace")
    secret = os.urandom(32)
    jobs = []
    competitor = Competitor() if case in ("tcp", "probe") else None
    rivals = [competitor] + [Competitor() for _ in range(flows-1)] if competitor else []
    for rival in rivals:
        rival.connect()
    if rivals and split is not None:
        split([r.rx.getsockname()[1] for r in rivals])
    marks = {}
    lines = []
    try:
        for role in ("server", "client"):
            job = sp.Popen([binary, "--ignored", "independent_peer", "--nocapture"],
                           stdin=sp.PIPE, stdout=sp.PIPE,
                           env=dict(os.environ, ROLE=role, SCENARIO=case))
            jobs.append(job)
            job.stdin.write(secret)
            job.stdin.close()
            if role == "server":
                if not any(s.strip() == b"bound" for s in job.stdout):
                    raise RuntimeError("server failed before bind")
        for raw in jobs[1].stdout:
            line = raw.decode().strip()
            lines.append(line)
            if line.startswith("progress "):
                _, count, when = line.split()
                if competitor:
                    competitor.records = int(count)
                    if int(count) == START:
                        if impair:
                            impair()
                        for rival in rivals:
                            rival.start()
                    if CONTINUOUS and int(count) == 448:
                        competitor.finish()
                if int(count) % 64:
                    continue
                mib = int(count) // 64
                marks[mib] = float(when)
                if case == "changing" and mib in (2, 4):
                    shape(8 if mib == 2 else 20)
        lines.extend(s.decode().strip() for s in jobs[0].stdout)
        if any(j.wait(timeout=5) for j in jobs):
            raise RuntimeError((case, lines))
    finally:
        for job in jobs:
            if job.poll() is None:
                job.kill()
            job.wait()
        for rival in rivals:
            if rival.threads[0].ident is not None:
                rival.stop()
    _, records, seconds, gap = next(s.split() for s in lines if s.startswith("received "))
    assert f"served {records}" in lines
    if case.startswith("burst"):
        assert [int(s.split()[1]) for s in lines if s.startswith("erased ")] == list(
            range(400, 400 + int(case[5:])))
    elif case == "bad_tag":
        assert sum(s.startswith("invalid before ") for s in lines) == 4
    elif case == "delayed":
        assert "duplicate request_ack" in lines
    elif case not in ("steady", "changing", "tcp", "probe"):
        assert f"suppressed {case}" in lines
    if case == "final_ack":
        assert "duplicate final_ack" in lines
    extra = "-"
    if case == "changing":
        extra = ",".join(f"{(b-a)/(marks[b]-marks.get(a,0)):.3f}" for a, b in ((0, 2), (2, 4), (4, 8)))
    if competitor:
        records_during, concurrent = competitor.totals
        assert concurrent > 0
        if LONG:
            assert marks[24] - marks[START//64] >= SECONDS, "sample ended early"
        elapsed = marks[7]-marks[1] if CONTINUOUS else SECONDS
        extra = f"{records_during/64/elapsed:.3f},{concurrent/1048576/elapsed:.3f}"
        for rival in rivals[1:]:
            assert rival.totals[1] > 0
            extra += f",{rival.totals[1]/1048576/elapsed:.3f}"
    pressure = next(s for s in lines if s.startswith("pressure ")).split()[1:]
    if flows > 1:
        pressure.extend(next(s for s in lines if s.startswith("timing ")).split()[1:])
    return " ".join((case, records, seconds, f"{int(records)/64/float(seconds):.3f}", gap, extra, *pressure))


def build_peer():
    build = sp.check_output(["cargo", "test", "--release", "--locked", "--features",
                             "rust", "--no-run", "--message-format=json"])
    binary, = [m["executable"] for m in map(json.loads, build.splitlines())
               if m.get("executable") and m["profile"]["test"]]
    return binary


def main():
    if LONG and (CONTINUOUS or START not in (64,192)):
        sys.exit("PEERS_LONG requires a fixed trial with start at 1 or 3 MiB")
    if os.getenv("PEERS_RECOVERY", "head") not in ("head", "selective", "bounded", "guarded"):
        sys.exit("PEERS_RECOVERY must be head, selective, bounded or guarded")
    if os.getenv("PEERS_CONTROLLER", "legacy") not in ("legacy", "adaptive"):
        sys.exit("PEERS_CONTROLLER must be legacy or adaptive")
    if len(sys.argv) == 1:
        sp.run(["unshare", "-Urn", sys.executable, __file__, build_peer()], check=True, timeout=240)
        return
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("isolated loopback required")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    print("case records seconds MiB/s gap_ms phases_or_concurrent_MiB/s "
          "min_decision_window max_decision_rtt_ms probes retries", flush=True)
    cases = ("tcp",) if CONTINUOUS else (
        "bad_tag", "cancel", "cancel_ack", "request", "delayed", "close", "final", "final_ack",
        "steady", "changing", "tcp", "probe")
    for case in cases:
        if case == "probe" and os.getenv("PEERS_CONTROLLER") == "adaptive":
            continue  # The 16-chunk floor is a legacy-only diagnostic.
        print(trial(sys.argv[1], case), flush=True)


if __name__ == "__main__":
    main()

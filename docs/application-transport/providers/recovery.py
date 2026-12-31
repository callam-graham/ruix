"""Instrument both smoltcp variants and two Ruix windows in disposable offline builds."""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess as sp
import sys
import tempfile

os.chdir(Path(__file__).resolve().parent)


def build(root):
    meta = json.loads(sp.check_output(["cargo", "metadata", "--format-version", "1",
                                       "--locked", "--offline", "--features", "integrated"]))
    src, = [Path(p["manifest_path"]).parent for p in meta["packages"]
            if p["name"] == "smoltcp" and p["version"] == "0.14.0"]
    project = root / "docs/application-transport/providers"
    project.mkdir(parents=True)
    (root / "crates").symlink_to(Path("../../../crates").resolve())
    (project.parent / "delivery").symlink_to(Path("../delivery").resolve())
    for name in ["src", "examples", "transport"]:
        shutil.copytree(name, project / name)
    for name in ["Cargo.toml", "Cargo.lock", "draft0.txt", "draft1.txt"]:
        shutil.copy(name, project)
    shutil.copytree(src, project / "smoltcp")
    with (project / "Cargo.toml").open("a") as f:
        f.write('\n[patch.crates-io]\nsmoltcp = { path = "smoltcp" }\n')
    sp.run(["cargo", "update", "--offline", "-p", "smoltcp"], cwd=project, check=True)
    path = project / "smoltcp/src/socket/tcp.rs"
    text = path.read_text()
    for mark, event in [('net_debug!("retransmitting after rto");', "rto"),
                        ('net_debug!("retransmitting for fast-retransmit");', "fast")]:
        if text.count(mark) != 1:
            raise RuntimeError(mark)
        text = text.replace(mark, mark + f' std::eprintln!("event {event} {{}}", cx.now().total_millis());')
    old = "const RTTE_MIN_RTO: u32 = 1000;"
    if text.count(old) != 1:
        raise RuntimeError(old)
    for floor in ("1000", "200"):
        path.write_text(text.replace(old, old.replace("1000", floor)))
        build = sp.check_output(["cargo", "test", "--release", "--features", "integrated",
                                 "--frozen", "--no-run", "--message-format=json"], cwd=project)
        binary, = [m["executable"] for m in map(json.loads, build.splitlines())
                   if m.get("executable") and m["profile"]["test"]]
        shutil.copy(binary, root / floor)


def run(root):
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("isolated loopback required")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
    print("case trial variant gap_ms MiB/s packets recovery_events_ms_or_owned_chunk", flush=True)
    for case in ("steady", "loss", "middle"):
        for trial in range(1, 4):
            for floor in (("1000", "200", "ruix8", "ruix32") if trial % 2 else ("ruix32", "ruix8", "200", "1000")):
                sp.run(["tc", "qdisc", "replace", "dev", "lo", "root", "netem",
                        "delay", "10ms", "rate", "20mbit"], check=True)
                env = dict(os.environ, TMPDIR=str(root), STREAM_CASE=case, TRACE_RECOVERY="1",
                           CARRIER="adaptive", WINDOW="8")
                for key in ("RX4", "ACK5", "COALESCE"):
                    env.pop(key, None)
                binary, test = floor, "integrated_stream"
                if floor.startswith("ruix"):
                    env.update(OWNED_WINDOW=floor[4:], OWNED_CASE=case, DRAFT_CASE="clean")
                    binary, test = "1000", "isolated_draft"
                r = sp.run([root / binary, "--ignored", test, "--nocapture"],
                           env=env, capture_output=True, text=True, timeout=100)
                if r.returncode:
                    raise RuntimeError(r.stderr)
                row, = [line.split() for line in r.stdout.splitlines() if line.startswith("stream ")]
                events = [line[6:].replace(" ", "@") for line in r.stderr.splitlines()
                          if line.startswith("event ")]
                print(case, trial, floor, row[5], row[4], row[7], ",".join(events) or "-", flush=True)


if len(sys.argv) == 1:
    if any(k.startswith("SMOLTCP_") for k in os.environ):
        sys.exit("remove smoltcp overrides")
    with tempfile.TemporaryDirectory(dir="target") as tmp:
        root = Path(tmp).resolve()
        build(root)
        sp.run(["unshare", "-Urn", sys.executable, __file__, root], check=True)
else:
    run(Path(sys.argv[1]))

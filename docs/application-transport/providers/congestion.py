"""Compare two Ruix controllers against Linux TCP in fresh namespaces."""
import concurrent.futures
import json
import os
import socket
import subprocess as sp
import sys

import peers


def tc(*args):
    sp.run(["tc", *args], check=True)


def measure(binary, rate, delay, limit, profile=None, seed=None, age=None):
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("isolated loopback required")
    sp.run(["ip", "link", "set", "lo", "mtu", "1280", "gso_max_segs", "1", "gso_max_size", "1280", "up"], check=True)

    def queues(ports):
        # Traffic to the two receivers shares the forward queue.
        # All other traffic (including both ACK streams) uses the reverse.
        tc("qdisc", "add", "dev", "lo", "root", "handle", "1:", "prio",
           "bands", "2", "priomap", *(["1"] * 16))
        for protocol, dest in [("17", "41401")] + [("6", str(p)) for p in ports]:
            tc("filter", "add", "dev", "lo", "protocol", "ip", "parent", "1:",
               "prio", protocol, "u32", "match", "ip", "protocol", protocol,
               "0xff", "match", "ip", "dport", dest, "0xffff", "flowid", "1:1")
        for band in ("1", "2"):
            tc("qdisc", "add", "dev", "lo", "parent", f"1:{band}", "handle",
               f"{band}0:", "netem", "limit", limit, "delay", f"{delay}ms",
               "rate", f"{rate}mbit")

    def impair():
        for band in ("1", "2"):
            jitter = ["0.5ms"] if profile in ("jitter", "both") else []
            loss = ["loss", "random", "0.2%"] if profile in ("loss", "both") else []
            tc("qdisc", "change", "dev", "lo", "parent", f"1:{band}", "handle",
               f"{band}0:", "netem", "limit", limit, "delay", f"{delay}ms",
               *jitter, *loss, "rate", f"{rate}mbit", "seed", str(int(seed)+int(band)-1))

    if age is not None:
        os.environ["PEERS_AGE"] = age
    result = peers.trial(binary, "tcp", split=queues, impair=impair if profile else None,
                         flows=2 if age is not None else 1)
    if profile:
        print(profile, seed, end=" ")
    stats = json.loads(sp.check_output(["tc", "-s", "-j", "qdisc", "show", "dev", "lo"]))
    paths = {q["handle"]: q for q in stats if q["kind"] == "netem"}
    forward, reverse = paths["10:"], paths["20:"]
    assert forward["bytes"] >= 8 * 1048576 and reverse["bytes"] > 0, stats
    if peers.LONG:
        rates = list(map(float, result.split()[5].split(",")))
        fairness = sum(rates)**2/(len(rates)*sum(r*r for r in rates))
        print(os.environ["PEERS_LONG"], os.environ["PEERS_RECOVERY"], f"{fairness:.3f}", end=" ")
    print(rate, delay, limit, os.environ["PEERS_CONTROLLER"], result,
          forward["drops"], reverse["drops"], flush=True)


def run(args):
    binary, params, mode, start, recovery = args
    env = dict(os.environ, PEERS_CONTROLLER=mode, PEERS_RECOVERY=recovery)
    if start:
        env["PEERS_LONG"] = str(start)
    return sp.check_output(["unshare", "-Urn", sys.executable, __file__, binary,
                            *map(str, params)], text=True, timeout=115,
                           env=env).strip()


if peers.CONTINUOUS:
    sys.exit("unset PEERS_CONTINUOUS for the fixed-duration comparison")
if len(sys.argv) == 1 or sys.argv[1:] in (["--long"], ["--impaired"], ["--multi"]):
    binary = peers.build_peer()
    multi = sys.argv[1:] == ["--multi"]
    impaired = multi or sys.argv[1:] == ["--impaired"]
    if impaired:
        print("profile seed", end=" ")
    long = len(sys.argv) == 2
    if long:
        print("start_MiB recovery Jain", end=" ")
    extra = "age_pct fast timer " if multi else ""
    names = "ruix,tcp1,tcp2" if multi else "ruix,tcp"
    print(f"Mbit delay_ms limit controller case records seconds MiB/s gap_ms {names}_MiB/s "
          f"min_window max_rtt_ms probes retries {extra}forward_drops reverse_drops", flush=True)
    paths = [(20, 10, 160), (20, 10, 40), (8, 5, 40), (20, 30, 80)]
    if multi:
        jobs = [(binary, (20, 10, 40, profile, seed, age), "adaptive", 1, "bounded")
                for profile in ("jitter", "both") for seed in (17,41) for age in (0,110)]
    elif impaired:
        jobs = [(binary, (20, 10, 40, profile, seed), "adaptive", 1, recovery)
                for seed in (17, 41) for profile in ("loss", "jitter", "both")
                for recovery in ("bounded", "guarded")]
    elif long:
        jobs = [(binary, path, "adaptive", start, recovery)
                for path in paths[1:] for start in (1, 3)
                for recovery in ("head", "selective", "bounded")]
    else:
        jobs = [(binary, path, mode, None, "head") for path in paths
                for mode in ("legacy", "adaptive")]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        for result in pool.map(run, jobs):
            print(result, flush=True)
else:
    measure(*sys.argv[1:])

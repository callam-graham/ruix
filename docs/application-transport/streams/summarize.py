"""Summarize 30 paired loopback trials. Nearest-rank p95."""
import csv
import sys
from statistics import median
from pathlib import Path

paths = list(map(Path, sys.argv[1:])) or sorted(Path(__file__).parent.glob("rtt80-loss*.csv"))
for path in paths:
    with path.open() as f:
        rows = list(csv.DictReader(f))
    assert len(rows) == 60
    for protocol in ("tcp", "quic"):
        subset = [r for r in rows if r["protocol"] == protocol]
        assert [int(r["sample"]) for r in subset] == list(range(30))
        for key in ("cold_us", "warm_us"):
            ms = sorted(int(r[key]) / 1000 for r in subset)
            print(path.name, protocol, key, f"median {median(ms):.1f} ms, p95 {ms[28]:.1f} ms")

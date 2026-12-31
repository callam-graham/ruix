"""Reproduce the public NIST ACVP ML-KEM-768 decapsulation sample."""
import hashlib
import json
from pathlib import Path
from urllib.request import urlopen

rev = "3adf0837732eab0f801b387692b2db2166687208"
url = (f"https://raw.githubusercontent.com/usnistgov/ACVP-Server/{rev}/"
       "gen-val/json-files/ML-KEM-encapDecap-FIPS203/internalProjection.json")
with urlopen(url, timeout=30) as response:
    data = response.read()
if hashlib.sha256(data).hexdigest() != "42d4cf0816c9998fd43259ffd28773944be096a94dff2140346fa3f6de75f055":
    raise ValueError("unexpected ACVP source")
group, = [g for g in json.loads(data)["testGroups"]
          if g["parameterSet"] == "ML-KEM-768" and g["function"] == "decapsulation"]
if [t["tcId"] for t in group["tests"]] != list(range(86, 96)):
    raise ValueError("unexpected ACVP cases")
Path(__file__).with_name("acvp.bin").write_bytes(b"".join(
    bytes.fromhex(t[key]) for t in group["tests"] for key in ("dk", "c", "k")))

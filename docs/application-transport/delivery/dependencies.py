"""Project the existing Noise build graph if only the protocol wrapper changes."""
import re
import subprocess

tree = subprocess.check_output([
    "cargo", "tree", "--locked", "--edges", "normal,build", "--prefix", "depth",
    "--format", "{p}", "--no-dedupe",
], text=True)
stack = []
all_packages = set()
retained = set()
primitives = {"chacha20poly1305", "getrandom", "ml-kem", "rand_core",
              "sha2", "x25519-dalek", "zeroize"}
for line in tree.splitlines():
    depth, name, version = re.fullmatch(r"(\d+)(\S+) (v\S+).*", line).groups()
    depth = int(depth)
    stack[depth:] = [name]
    if depth == 0:
        continue
    all_packages.add((name, version))
    if stack[1] != "clatter" or (depth >= 2 and stack[2] in primitives):
        retained.add((name, version))
print("Current packages", len(all_packages))
print("Retained under stated assumptions", len(retained))
for name, version in sorted(all_packages - retained):
    print(name, version)

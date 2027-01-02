"""Package only the lab sources and public evidence. No Git metadata or build outputs."""
import gzip
import hashlib
import io
from pathlib import Path
import tarfile

here = Path(__file__).resolve().parent
root = here.parents[2]
lab = here.parent
connect = root / "crates/connect"
paths = {root / "LICENSE", lab / "delivery/src/host.rs", lab / "delivery/src/flow.rs"}
for directory, patterns in (
    (connect, ["*.md", "Cargo.toml", "src/**/*.rs", "verification/*.rs", "verification/README.md", "tests/**/*.rs"]),
    (lab, ["*.md"]),
    (lab / "storage-probe", ["README.md", "Cargo.toml", "Cargo.lock", "src/*.rs"]),
    (here, ["Cargo.toml", "Cargo.lock", "acvp.bin", "draft0.txt", "draft1.txt", "wire1.txt",
            "multi-results.txt", "src/**/*.rs", "examples/reference.rs", "review.sh",
            "snapshot.py", "lab-build.sh", "two-host.sh", "selah.py", "power-cut.py", "physical-checkpoint.sh", "revoke.py", "peers.py", "congestion.py", "transport/Cargo.toml",
            "transport/README.md", "transport/src/**/*.rs", "transport/tests/**/*.rs"]),
):
    for pattern in patterns:
        paths.update(directory.glob(pattern))
files = {}
for path in sorted(paths):
    if path.resolve() != path or not path.is_file():
        raise ValueError(path)
    files[path.relative_to(root).as_posix()] = path.read_bytes()
files["README.md"] = b"""# Ruix Connect review snapshot

Start with [the review brief](docs/application-transport/crypto-review.md).
Run `sha256sum -c SHA256SUMS` here before reproducing results. The scope
is the isolated provider workspace. The parent Ruix workspace, historical
benchmarks and some background links are outside this source subset.
"""
files["SHA256SUMS"] = "".join(
    f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in files.items()
).encode()
out = io.BytesIO()
with gzip.GzipFile(fileobj=out, mode="wb", mtime=0) as gz:
    with tarfile.open(fileobj=gz, mode="w", format=tarfile.GNU_FORMAT) as tar:
        for name, data in files.items():
            info = tarfile.TarInfo("ruix-connect-review/" + name)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
digest = hashlib.sha256(out.getvalue()).hexdigest()
dest = root / "target" / f"ruix-connect-review-{digest[:12]}.tar.gz"
dest.parent.mkdir(exist_ok=True)
dest.write_bytes(out.getvalue())
print(digest, dest)

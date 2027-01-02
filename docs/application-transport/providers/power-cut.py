"""Kill only disposable QEMU guests. Inputs are a Ruix kernel, BusyBox and musl."""
from pathlib import Path
import shutil
import subprocess
import argparse
import tempfile
import time

HERE = Path(__file__).resolve().parent
TARGET = HERE.parents[2] / "target"
TARGET.mkdir(exist_ok=True)


def boot(root, kernel, action, marker):
    log = root / f"{action}.log"
    with log.open("wb") as out, subprocess.Popen([
        "qemu-system-x86_64", "-m", "512M", "-cpu", "max", "-smp", "2",
        "-display", "none", "-serial", "stdio", "-monitor", "none",
        "-nic", "none", "-no-reboot", "-kernel", kernel,
        "-initrd", root / "initrd", "-append",
        f"console=ttyS0 quiet panic=1 rdinit=/init CONNECT_BOOT={action}",
        "-drive", f"file={root}/disk,format=raw,if=virtio,cache=none",
    ], stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL) as vm:
        try:
            deadline = time.monotonic() + 120
            while vm.poll() is None and time.monotonic() < deadline:
                if marker in log.read_bytes().splitlines():
                    print(action, marker.decode(), flush=True)
                    return
                time.sleep(0.02)
            raise RuntimeError(log.read_text(errors="replace")[-1600:])
        finally:
            vm.kill()
            vm.wait()


def under_load(root, kernel, after):
    # Count complete serial lines only. A cut can truncate the last line.
    boot(root, kernel, "load", f"ACK {after - 1}".encode())
    lines = (root / "load.log").read_bytes().split(b"\n")[:-1]
    acks = [int(line.split()[1]) for line in lines if line.startswith(b"ACK ")]
    if acks != list(range(len(acks))) or not after <= len(acks) < 256:
        raise RuntimeError(f"invalid acknowledgement sequence {acks}")
    boot(root, kernel, "inspect", b"PREFIX-PASSED")
    recovered, = [int(line.split()[1]) for line in (root / "inspect.log").read_bytes().splitlines()
                  if line.startswith(b"RECOVERED ")]
    print(f"acknowledged={len(acks)} recovered={recovered}")
    if not len(acks) <= recovered <= len(acks) + 1:
        raise RuntimeError("unexpected recovered prefix")


def run(root, kernel, busybox, libc, *, prepare_only, after):
    for path in (kernel, busybox, libc):
        if not path.is_file() or not path.stat().st_size:
            raise ValueError(path)
    if not shutil.which("qemu-system-x86_64"):
        raise RuntimeError("missing qemu-system-x86_64")
    subprocess.run(["bash", "lab-build.sh", root], cwd=HERE, check=True)
    fs = root / "fs"
    for name in ("bin", "dev", "proc", "sys", "lib", "data", "tmp"):
        (fs / name).mkdir(parents=True)
    for src, dest in ((busybox, "bin/busybox"), (libc, "lib/ld-musl-x86_64.so.1"),
                      (root / "probe", "probe")):
        shutil.copyfile(src, fs / dest)
        (fs / dest).chmod(0o755)
    (fs / "bin/sh").symlink_to("busybox")
    (fs / "init").write_text("""#!/bin/sh
set -ex
/bin/busybox mount -t devtmpfs none /dev
/bin/busybox mount -t proc none /proc
/bin/busybox mount -t sysfs none /sys
/bin/busybox mount -t ext4 /dev/vda /data
/probe --nocapture --ignored --exact handshake::freshness::authority::power_cut
exec /bin/busybox sleep 180
""")
    (fs / "init").chmod(0o755)
    with (root / "initrd").open("wb") as out:
        subprocess.run(["cpio", "-o", "-H", "newc", "--owner=0:0"], cwd=fs,
                       input="".join(f"{p.relative_to(fs)}\n" for p in fs.rglob("*")),
                       stdout=out, text=True, check=True)
    with (root / "disk").open("xb") as disk:
        disk.truncate(256 << 20)
    subprocess.run(["/sbin/mkfs.ext4", "-q", root / "disk"], check=True)
    if prepare_only:
        with (root / "initrd").open("rb") as archive:
            entries = subprocess.check_output(["cpio", "-it"], stdin=archive, text=True)
        required = {"init", "bin/sh", "bin/busybox", "lib/ld-musl-x86_64.so.1", "probe"}
        if not required.issubset(entries.splitlines()):
            raise RuntimeError("incomplete initramfs")
        subprocess.run(["/sbin/e2fsck", "-fn", root / "disk"], check=True)
        subprocess.run([root / "probe", "--exact",
                        "handshake::freshness::authority::clean_rehearsal"], check=True)
        print("Prepared temporary guest files and rehearsed locally. No VM started.")
        return
    if after is not None:
        return under_load(root, kernel, after)
    for action in ("write", "advance", "reserve", "hold"):
        boot(root, kernel, action, b"CUT-READY")
    boot(root, kernel, "check", b"RECOVERY-PASSED")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--under-load", type=int, metavar="N",
                      help="interrupt continuous reservations after observing N acknowledgements")
    mode.add_argument("--prepare-only", action="store_true",
                        help="inspect disposable files and rehearse locally without booting QEMU")
    for name in ("kernel", "busybox", "libc"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    if args.under_load is not None and not 1 <= args.under_load <= 200:
        parser.error("choose 1 to 200 acknowledgements")
    with tempfile.TemporaryDirectory(dir=TARGET) as temp:
        run(Path(temp), args.kernel, args.busybox, args.libc, prepare_only=args.prepare_only, after=args.under_load)

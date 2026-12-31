"""Bounded streaming over isolated, shaped loopback. Run from this directory."""
import os
import socket
import subprocess as sp
import sys
import tempfile

if len(sys.argv) == 1:
    for mode in ("noise", "tls"):
        sp.run(["cargo", "build", "--release", "--locked", "--bin", "compare",
                "--no-default-features", "--features", mode], check=True)
        sp.run(["strip", "-o", "target/release/"+mode, "target/release/compare"], check=True)
    os.execvp("unshare", ["unshare", "-Urn", sys.executable, __file__, "isolated"])

if socket.if_nameindex() != [(1, "lo")]:
    sys.exit("requires isolated loopback")
sp.run(["ip", "link", "set", "lo", "mtu", "1280", "up"], check=True)
print("profile mode depth clients records MiB/s peak_segments packets", flush=True)
with tempfile.TemporaryDirectory(dir="target") as root:
    for profile, args in [
        ("near", "delay 1ms"),
        ("remote", "delay 20ms rate 20mbit"),
        ("busy", "delay 20ms loss 0.5% rate 8mbit"),
    ]:
        sp.run(["tc","qdisc","replace","dev","lo","root","netem",*args.split()],check=True)
        for depth, clients in [(1,1),(8,1),(8,2)]:
            for mode in ("noise","tls"):
                env = dict(os.environ, TMPDIR=os.path.abspath(root), PIPELINE=str(depth))
                procs = [sp.Popen(["target/release/"+mode],stdout=sp.PIPE,env=env,text=True)
                         for _ in range(clients)]
                for proc in procs:
                    result = proc.communicate(timeout=100)[0].strip()
                    if proc.returncode or not result.startswith("32 "):
                        raise RuntimeError(result)
                    print(profile,mode,depth,clients,result,flush=True)
    sp.run(["tc","qdisc","replace","dev","lo","root","netem","delay","20ms","rate","20mbit"],check=True)
    for depth in (1,8):
        env["PIPELINE"]=str(depth)
        procs=[sp.Popen(["target/release/"+mode,"long"],stdout=sp.PIPE,env=env,text=True)
               for mode in ("noise","tls")]
        for mode,proc in zip(("noise","tls"),procs):
            result=proc.communicate(timeout=100)[0].strip()
            if proc.returncode or not result.startswith("256 "):
                raise RuntimeError(result)
            print("long",mode,depth,2,result,flush=True)
    for mode in ("noise","tls"):
        result=sp.check_output(["target/release/"+mode,"revoke"],env=env,text=True,timeout=100)
        print("revoked",mode,result.strip(),flush=True)

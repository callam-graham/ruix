"""Count Linux package versions for the carrier and candidate crypto stacks."""
import re
import subprocess as sp


def tree(mode):
    text = sp.check_output(["cargo", "tree", "--frozen", "--no-default-features",
                            "--features", mode, "--target", "x86_64-unknown-linux-gnu",
                            "--edges", "normal,build", "--prefix", "depth",
                            "--format", "{p}", "--no-dedupe"], text=True)
    stack = []
    for line in text.splitlines():
        depth, name, version = re.fullmatch(r"(\d+)(\S+) (v\S+).*", line).groups()
        depth = int(depth)
        stack[depth:] = [(name, version)]
        if depth:
            yield tuple(stack[1:])


def closure(paths, roots):
    return {path[-1] for path in paths if path[0][0] in roots}


tls = list(tree("tls,smoltcp"))
noise = list(tree("noise,smoltcp"))
carrier = closure(tls, {"smoltcp"})
print("smoltcp closure", len(carrier), sorted(carrier))
print("TLS bindings and carrier", len(closure(tls, {"openssl", "smoltcp"})))
print("Noise fixture and carrier", len(closure(noise, {"clatter", "smoltcp", "hmac"})))
primitives = {"chacha20poly1305", "getrandom", "ml-kem", "rand_core",
              "sha2", "x25519-dalek", "zeroize"}
projected = closure(noise, {"smoltcp", "hmac", "sha2"})
projected.update(path[-1] for path in noise if path[0][0] == "clatter"
                 and len(path) > 1 and path[1][0] in primitives)
print("Projected fixed Rust primitives and carrier", len(projected))

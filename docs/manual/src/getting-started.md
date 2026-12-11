# Getting started

## What you need

- An x86_64 Linux machine with unprivileged user namespaces (most
  distributions allow them; Ubuntu 24.04 needs
  `sysctl kernel.apparmor_restrict_unprivileged_userns=0`).
- [Bubblewrap](https://github.com/containers/bubblewrap) at
  `/usr/bin/bwrap` (the build sandbox), Git, and a Rust toolchain to build
  ruix itself.
- For machine images: QEMU to try them, and, for a static `ruix` and
  `steelman` to put in them, `x86_64-linux-musl-gcc`.

## Build ruix

```sh
git clone https://github.com/callam-graham/ruix
cd ruix
cargo build --release -p ruix-cli
export PATH="$PWD/target/release:$PATH"
ruix help
```

ruix itself is also built from source by the bootstrap chain
(`scheme/chains/r5.scm`); `cargo build` is the quick way in.

## Use the published substitutes

The chain's outputs are published as signed substitutes on GitHub. Tell
ruix where they are, and which key to trust, in
`~/.config/ruix/substitutes`:

```sh
mkdir -p ~/.config/ruix
{
  echo '[substitutes]'
  curl -s 'https://api.github.com/repos/callam-graham/ruix/releases?per_page=100' |
    python3 -c 'import json, sys
for r in json.load(sys.stdin):
    if r["tag_name"].startswith("substitutes-"):
        print("url = https://github.com/callam-graham/ruix/releases/download/" + r["tag_name"])'
  grep -v '^#' keys/substitutes.pub | sed 's/^/trusted-key = /'
} > ~/.config/ruix/substitutes
```

The key is a hybrid post-quantum key (ML-DSA-65 with Ed25519); a substitute
is accepted only if both signatures verify and its content matches its
hash. Without this file, ruix builds everything from source, which takes
days for the full chain.

## Build a package

```sh
ruix build scheme/packages/hello.scm --store ~/ruix-store
```

ruix evaluates the recipe, fetches what it needs (the toolchain as
substitutes, GNU Hello's source from its mirrors, checked against its
SHA-256), builds Hello and its test suite in the sandbox and prints the
outputs' store paths:

```text
/ruix/store/houjt7y4…-hello-2.12.2-check-out
/ruix/store/2xt6nrn7…-hello-2.12.2-out
```

Store paths are *logical*: `/ruix/store/<hash>-<name>-<output>`. In a store
of your own the files are at `~/ruix-store/store/<hash>-<name>-<output>`;
on a ruix machine the store is `/ruix` itself.

```sh
~/ruix-store/store/2xt6nrn7*-hello-2.12.2-out/bin/hello
# Hello, world!
```

To use packages from the command line, add them to a profile
(`ruix install scheme/packages/hello.scm`) or run a shell with them
(`ruix shell scheme/packages/hello.scm -- hello`): see
[Profiles, shells and packs](profiles.md).

## Build and boot a machine

`scheme/systems/example.scm` is a small machine: DHCP, NTP, system
logging and an SSH server. Put your own SSH public key in it (an
`ssh-mldsa44-ed25519` key from OpenSSH 10.6 or later; the server only
offers post-quantum host keys and key exchange), then:

```sh
gen=$(ruix system build scheme/systems/example.scm --store ~/ruix-store | tail -n1)
cargo build --release --target x86_64-unknown-linux-musl -p ruix-supervisor --bin steelman
cargo build --release --target x86_64-unknown-linux-musl -p ruix-cli
ruix image "$gen" --store ~/ruix-store \
  --init target/x86_64-unknown-linux-musl/release/steelman \
  --ruix target/x86_64-unknown-linux-musl/release/ruix \
  --output example.img --size-mib 1024
qemu-system-x86_64 -m 1024 -drive file=example.img,format=raw \
  -netdev user,id=n,hostfwd=tcp::2222-:22 -device e1000,netdev=n \
  -nographic
```

The image boots with Syslinux into the generation; `steelman`, ruix's PID 1,
starts the services. Log in with `ssh -p 2222 root@127.0.0.1`.

From there, change the system file, `ruix system build` it again, and
deploy the new generation to the running machine with `ruix deploy` (or
install it on a disk with `ruix system install`): see the
[Cookbook](cookbook.md) and [Live systems and deployment](deployment.md).

## Check ruix itself

```sh
cargo test --workspace     # needs Bubblewrap and user namespaces
ruix check-recipes         # every recipe, library and system evaluates
```

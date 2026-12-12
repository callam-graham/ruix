# Introduction

ruix is a declarative, reproducible Linux distribution and package manager
for servers and homelabs. It follows [GNU Guix](https://guix.gnu.org)'s
architecture, in Rust, with package and system definitions written in
[Steel](https://github.com/mattwparas/steel), a Scheme:

- **Packages are derivations.** A recipe declares a package's pinned
  sources, its inputs and how to build it. Builds run in a sandbox without
  network access and land in an immutable store under a path derived from
  everything that went into them, so the same recipe always means the same
  output, and outputs never overwrite each other.
- **Everything starts from source.** ruix builds its whole toolchain, from a
  few hundred bytes of hex0 machine code through GCC, the C library, the
  kernel and Rust, from pinned source archives
  ([live-bootstrap](https://github.com/fosslinux/live-bootstrap)'s path),
  and the chain is bit-for-bit reproducible. Signed substitutes (prebuilt
  outputs) mean you rarely have to build it yourself.
- **Machines are declared.** An `operating-system` lists a machine's
  kernel, file systems, accounts and services. Each build of it is a
  *generation*; switching to a new one is atomic, and rolling back is one
  command or a boot-menu choice.
- **Security first.** Services run as their own accounts in sandboxes or
  containers (only their own store closure visible, cgroup limits, a
  system call filter), and WebAssembly components get only what they are
  granted; a reverse proxy with post-quantum TLS sits in front of them;
  secrets never enter the store; all signatures and key exchanges are
  post-quantum (ML-DSA and ML-KEM hybrids); channels are authenticated Git
  repositories; vulnerability checks and grafts deliver fixes quickly.

ruix targets x86_64 and is young. This manual covers what works today;
the [roadmap](https://github.com/callam-graham/ruix/blob/main/docs/roadmap-after-phase7.md)
lists what is planned, and [Design decisions](reference/design-decisions.md)
where ruix deliberately differs from Guix and NixOS.

## How this manual is organised

- **Using ruix:** building ruix and your first package and machine, the
  concepts behind them, and recipes for common homelab tasks.
- **Machines:** the `operating-system` form and its services, deploying and
  switching live machines, and keeping them patched.
- **Packages:** writing package recipes (with a guide written for AI
  agents, which are expected to write many of them), profiles, and channels.
- **Reference:** every command (generated from ruix itself), the recipe
  language, and the design decisions.

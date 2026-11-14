# Phase 1 development test seed

The fixture is `tests/fixtures/seed.rs`, version 1. It writes bytes, copies a
file, tests whether a path can be read, and attempts a TCP connection. The
process exits nonzero on failed operations; tests must check that result. It is
only a sandbox test builder, not the Phase 3 Buildroot/Rust bootstrap seed.

Recorded build on Linux x86_64 with rustc 1.99.0
(`b940084d7eb6a299eb4bfeb8e34901bc051e7ac4`, LLVM 23.1.1,
`x86_64-unknown-linux-gnu`) and Debian glibc 2.41-12+deb13u4:

```sh
rustc --edition=2024 -C target-feature=+crt-static -C opt-level=2 -C strip=symbols tests/fixtures/seed.rs -o /tmp/ruix-phase0-seed
sha256sum tests/fixtures/seed.rs /tmp/ruix-phase0-seed
file /tmp/ruix-phase0-seed
```

Source SHA-256: `260f5b0f1afbfe87a4c1c84996b9bce6cf690f388d4fddee79b14b5ca39e6c71`.
Recorded binary SHA-256: `0edce75e3d3b2aaab8accfd7a81ea44b379d24a3684b0dd9e8865b5c20514ba1`.
`file` identifies this artifact as a statically linked x86-64 ELF PIE; it has
no shared-library runtime closure. It still relies on the host kernel and CPU.
The binary is not distributed in the repository. Preserve a copy of the actual
artifact and verify its hash before importing it as a named single-file seed;
never trust a path or build command in place of checking bytes. A locally rebuilt
artifact may differ with the toolchain or environment: record its provenance and
hash as a new seed instead of claiming the recorded hash is reproducible.
Phase 1 must implement and test seed import and verification.

For the gate, use the same imported seed to build A with `write` and B with
`copy` from A. Probe an undeclared host file with `read`, an input with `write`,
and a controlled host listener with `connect`; each must fail in the sandbox.
Use a listener that is actually reachable outside the sandbox, and avoid DNS so
network isolation is what the test measures. Also exercise a failed builder,
a seed hash mismatch, repeated builds and a fresh store as specified in the plan.

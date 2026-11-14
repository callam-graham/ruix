# Phase 1 development test seed

The fixture is `tests/fixtures/seed.rs`, version 2. It writes files and directories, copies inputs, checks the
environment, and probes file and network access. The
process exits nonzero on failed operations; tests must check that result. It is
only a sandbox test builder, not the Phase 3 Buildroot/Rust bootstrap seed.

Recorded build on Linux x86_64 with rustc 1.99.0
(`b940084d7eb6a299eb4bfeb8e34901bc051e7ac4`, LLVM 23.1.1,
`x86_64-unknown-linux-gnu`) and Debian glibc 2.41-12+deb13u4:

```sh
rustc --edition=2024 -C target-feature=+crt-static -C opt-level=2 -C strip=symbols tests/fixtures/seed.rs -o /tmp/ruix-phase1-seed
sha256sum tests/fixtures/seed.rs /tmp/ruix-phase1-seed
file /tmp/ruix-phase1-seed
```

Source SHA-256: `e5536012dc0c9ae0557d81b983533f63e58f26383f3dcbb0b77239a0564d6159`.
Recorded binary SHA-256: `13e0f89438b25f503eb01e9eb60f4582417a7152d0c12b83643162bb6d5a48ef`.
`file` identifies this artifact as a statically linked x86-64 ELF PIE; it has
no shared-library runtime closure. It still relies on the host kernel and CPU.
The binary is not distributed in the repository. Preserve a copy of the actual
artifact and verify its hash before importing it as a named single-file seed;
never trust a path or build command in place of checking bytes. A locally rebuilt
artifact may differ with the toolchain or environment: record its provenance and
hash as a new seed instead of claiming the recorded hash is reproducible.
The integration test compiles its own artifact and imports it with its actual hash.
Set `RUIX_TEST_EXPECTED_SEED_SHA256` to the recorded binary hash when running
the test on the recorded toolchain to require an exact artifact match.

For the gate, use the same imported seed to build A with `write-out` and B with
`copy-in` from A. Probe an undeclared host file with `read`, an input with `write`,
and a controlled host listener with `connect`; each must fail in the sandbox.
Use a listener that is actually reachable outside the sandbox, and avoid DNS so
network isolation is what the test measures. Also exercise a failed builder,
a seed hash mismatch, repeated builds and a fresh store as specified in the plan.

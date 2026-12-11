# Phase 18 gate: an agent writes a package from the guide alone

2026-12-11. A fresh agent (Claude Opus 5.5, as a subagent with no other
context) was told to package the latest GNU time following only
`docs/manual/src/agents.md`, reading only the files the guide names as
examples, and building into a store holding R2.12's toolchain.

Result: `scheme/packages/time.scm` (GNU time 1.10), unchanged since.

- **Source:** `time-1.10.tar.xz`, SHA-256
  `706bf7b8444ca9eb9037e9eda18e1d0eb7c2327ae7d8c2ce3a4823c5f80c7b11`, the
  same from mirrors.kernel.org and ftpmirror.gnu.org; its GNU signature
  verified with `gpgv` against the GNU keyring (Collin Funk, RSA key
  2371185508D1317BD578E5CC8CE6491AE30D7D75).
- `ruix eval`: passed.
- `ruix check-recipes`: passed ("checked 30 library file(s) and 32 recipe
  module(s)").
- `ruix lint scheme/packages/time.scm`: 0 errors (9 notes, all about the
  toolchain's single-URL sources).
- `ruix build`: "built 4, substituted 0, reused 40 derivation(s)";
  `time-1.10-out` and `time-1.10-check-out`; the test suite: 10 tests,
  9 passed, 1 skipped, 0 failed.
- The binary: `time --version` prints "time (GNU Time) 1.10";
  `time -f '%e s %M KB' sleep 1` prints "1.00 s 2016 KB"; statically
  linked.

The agent read only `agents.md`, `scheme/packages/hello.scm` and
`scheme/lib/build-system.scm`. It reported eleven gaps (logical versus
backing store paths, where test results are, an mdBook include invisible
in the raw file, the environment and timeouts, signature checking, CPE
lookup, choosing a version and format, lint notes on the toolchain,
top-level names); the guide was revised to cover all of them.

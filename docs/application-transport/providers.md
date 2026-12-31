# Primitive provider evaluation

**Use RustCrypto and Dalek for the [isolated handshake](handshake.md).
Compare the portable libcrux ML-KEM implementation in the test runner.
Keep AWS-LC as an independent check and OpenSSL as the hybrid TLS reference.**
This is a research preference. No dependency was added to ruix-connect.
The draft construction still needs independent review.

## Evidence

The [standalone probe](providers/src/main.rs) generated disposable ML-KEM-768
keys, checked 1,184-byte public keys and 1,088-byte ciphertexts, and verified
matching shared secrets within and across providers in both directions.
Each individual build also exercised X25519, HMAC-SHA-256, HKDF-SHA-256
and ChaCha20-Poly1305 separately. These smoke tests use synthetic inputs.
They do not construct sessions or validate a key schedule. The two-provider
comparison is specific to ML-KEM. No credentials or secrets are printed.

Linux x86-64 and a disposable Android 15 x86-64 emulator ran all three
builds successfully. Android ARM64 linked successfully for API 26.
The two ARM64 binaries list only libc and libdl as dynamic dependencies.
Android runs used native executables via adb, outside the app sandbox.
No phone, JNI bridge, APK, Keystore integration or suspended application
lifecycle was tested.

| Stripped release probe | AWS-LC bytes | RustCrypto stack bytes | AWS / Rust packages |
|---|---:|---:|---:|
| Linux x86-64 | 3,034,608 | 492,552 | 13 / 52 |
| Android ARM64 | 2,154,976 | 409,368 | 13 / 51 |
| Android x86-64 | 2,389,392 | 505,512 | 13 / 52 |

[Raw results](providers/results.txt) include combined builds. Counts are
distinct Cargo packages in normal and build graphs including the probe.
They omit native subcomponents inside a crate. Sizes include Rust startup
and runtime, depend on linked code paths and exclude APK compression.
They provide no measure of security, speed or peak RAM.

## Choice and remaining risks

* [aws-lc-rs](https://docs.rs/aws-lc-rs/latest/aws_lc_rs/kem/) exposes
  ML-KEM directly. The isolated build matches the workspace versions
  1.19.0 and aws-lc-sys 0.47.0, with non-FIPS and alloc enabled. It
  provides the required primitives through one direct dependency. Its
  native code, assembly, FFI and build tooling expand the review beyond
  Cargo. A single provider also concentrates update risk. No validation
  or certification claim applies to this configuration.
* [RustCrypto ML-KEM](https://docs.rs/ml-kem/latest/ml_kem/) 0.3.8
  explicitly warns that the implementation lacks an independent audit.
  Its small Android binary is appealing. The [manifest](providers/Cargo.toml)
  combines seven direct dependencies, including Dalek for X25519. Check
  version overlap and secret lifetimes across APIs before reconsidering.
  Enabling zeroize for ML-KEM alone cannot guarantee complete erasure.
* [OpenSSL exposes ML-KEM in EVP](https://docs.openssl.org/3.5/man7/EVP_KEM-ML-KEM/).
  The locked Rust openssl 0.10.83 source exposes ML-KEM key identifiers
  but I found no matching safe encapsulation and decapsulation pair.
  Retain the existing TLS implementation. No Android OpenSSL build or
  new FFI layer was attempted. Packaging would require a maintained
  application library or documented [NDK API](https://developer.android.com/ndk/guides/stable_apis).

The size measurements above cover the original standalone probes. The
combined test runner now also exercises libcrux. The updated provider
lockfile scan checked 140 crates and reported no known vulnerabilities.
It flagged [RUSTSEC-2026-0173](https://rustsec.org/advisories/RUSTSEC-2026-0173.html)
for unmaintained proc-macro-error2 through hax-lib-macros 0.3.7,
hax-lib, core-models and libcrux-intrinsics. This appears with
`cargo tree --locked --all-features --target all -i proc-macro-error2`.
The three individual targets in check.sh each returned an empty reverse
tree. Recheck on any feature, target or version change.
The [known-answer checks and native source review](handshake.md) cover a subset.
Before adoption, apply the [assurance gates](assurance.md), review update
ownership, extend vector coverage, verify error and erasure behavior,
and measure startup, memory and latency on a physical ARM64 device.
Interoperability of generated inputs cannot settle these questions.

## Reproduce

In `docs/application-transport/providers` run the following.

```sh
cargo run --release --locked --features aws,rust
bash check.sh
bash emulator.sh
```

The first command is the Linux CI check. For the second set ANDROID_NDK_HOME
to the NDK root and install Rust targets aarch64-linux-android and
x86_64-linux-android. The measured build used NDK 26.3.11579264 on Linux.
For the last set ANDROID_HOME to an SDK with platform tools, emulator,
command-line tools and the API 35 default x86-64 system image. It uses
KVM, emulator port 5680 and adb server port 5068. Reserve those ports for
this test. The script deletes the temporary AVD on exit. The release
probes remain in the ignored target directory.

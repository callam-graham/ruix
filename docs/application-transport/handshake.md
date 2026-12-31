# Rust-first in-memory handshake experiment

The [test](providers/src/handshake.rs) implements the four ordered messages
and encrypted application records from [draft 0](../../crates/connect/FIXED-DRAFT.md)
in the isolated provider workspace. It imports the existing test-only
controller and wire reader. It uses disposable credentials.
Only the Rust provider is required for this experiment. Keep the hybrid
TLS fixture as a separately provisioned reference. No fallback is defined.

## What passed

Two peers use a random installation secret and independent ephemeral
keys. Each hashes its own sent and received serialized messages, including
headers. The receiver checks each Finished with the provider's MAC verification
API before committing that transition. The test compares both traffic keys
and both IVs and checks that the directions differ. It returns no traffic
material on a wrong credential, session mismatch, modification of any of
the four flights, all-zero client X25519 share, or revocation at the last
receive. Tests also inject a wrong inner PSK or context after successful
admission to check that Finished still rejects the exchange.

## Silent admission in memory

The [gate](providers/src/handshake/admission.rs) models one current grant,
a reserved session and a fixed source. M1 is 1,251 bytes including its
header. The fixture supplies it as two ordered version-2 envelopes of 1,200
and 199 bytes. Both sizes are checked before key derivation. Each packet
must have the expected binding, sequence and full HMAC. The gate reuses the
existing frame window and session advancement decisions. Only after both
checks and the M1 header check can the floor advance, the flight be copied
and the server peer be constructed. A later failure consumes the session.

Rejection produces no response and never calls the server continuation.
Tests exercise every truncated prefix and a one-bit change at every byte
of each packet, valid tags with inconsistent headers, wrong credentials,
revocation, reordered packets, duplicates and replay. The handshake test
also counts entropy draws to confirm denial precedes server encapsulation.
Client ML-KEM key generation still happens when preparing M1.

The default tests supply a complete pair and keep the floor in memory.
The separate [Linux UDP experiment](datagrams.md) adds partial arrivals,
reordering, persistent floors and reply accounting, and carries every
flight and record through authenticated envelopes.

## Independent draft vector

The [reference generator](providers/examples/reference.rs) builds the
successful exchange from the draft with separate serialization code,
libcrux ML-KEM and AWS-LC for the other primitives. It imports no fixture
code. The [public vector](providers/draft0.txt) uses repeated bytes 1
through 7 in draw order for the installation secret, ML-KEM seed, client
scalar, client random, encapsulation randomness, server scalar and server
random. Never provision these inputs. The generator only emits synthetic
values and accepts no credentials.

The RustCrypto and libcrux fixture runs compare the handshake PSK, both
opening packets, all four encoded flights, handshake secret, T2 through T4,
both keys and IVs, two data records and close in each direction. The
RustCrypto run uses a different ML-KEM provider from the generator. The
libcrux run shares that primitive. This is one independent encoding and
key schedule for a successful exchange. It cannot establish protocol
security or replace external review.

## Records and failure handling

The [record driver](providers/src/handshake/records.rs) handles exactly one
complete record per call. It checks a copy of the shared controller before
sealing and commits after writing the whole frame into memory. Each direction
has its own sequence and key. The receiver releases plaintext only after
authentication, acceptance by the controller and exact consumption of the
input. Every operation takes the traffic keys out of the channel. Only a
successful operation on a still-live channel puts them back.

Tests cover maximum-size data, reply after half-close, authenticated close,
replay, reflection, revocation, sequence and transcript mismatch, modified
data and tags, truncated and trailing bytes, invalid sizes and use after close.
A separate AWS-LC reader consumes both directions through sequence 257,
including the carry at 256 and a final empty close. It uses the receiver's
derived keys and constructs associated data from the actual header. This
checks the record encoding independently of the RustCrypto reader. Both
readers still rely on the same handshake implementation. The Verus proofs
cover the shared state transition, header functions and
[record decisions](../../crates/connect/verification/README.md#executable-controller-transitions). They do not cover
the new driver, key schedule, provider calls or erasure.

All seven randomness requests in a successful handshake go through a
fallible fill function. The test injects failure after writing one byte at
each position and checks that no channel or further draw follows. The
[adapters](providers/src/handshake/kem.rs) use a fresh 64-byte key seed and
independent 32-byte encapsulation randomness from the OS. Deterministic
provider entry points are confined to this experiment. Reusing inputs for
comparison occurs only in the cross-provider test.

## Known answers

The [suite](providers/src/vectors.rs) checks both RustCrypto and AWS-LC.
The [NIST ACVP sample](https://github.com/usnistgov/ACVP-Server/blob/3adf0837732eab0f801b387692b2db2166687208/gen-val/json-files/ML-KEM-encapDecap-FIPS203/internalProjection.json)
contributes all ten ML-KEM-768 decapsulation cases 86–95, five valid
and five modified ciphertexts. With the crux feature, libcrux joins both providers for these cases.
All three produced every expected
32-byte output, including implicit rejection. The test also checks the AWS
error result on truncated ciphertext. The Rust interface takes a fixed-size
ciphertext. Expanded private key import is confined to public test vectors.
The [extractor](providers/vectors.py) checks the source SHA-256 before
writing the 35,200-byte fixture. It concatenates the 2,400-byte dk,
1,088-byte c and 32-byte k in case order. CI consumes the local fixture
offline. These cases do not test deterministic ML-KEM key generation or
encapsulation and do not constitute [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)
certification.

The other checks use [RFC 7748 §6.1](https://www.rfc-editor.org/rfc/rfc7748#section-6.1)
for X25519, [RFC 4231 §4.2](https://www.rfc-editor.org/rfc/rfc4231#section-4.2)
for HMAC-SHA-256, [RFC 5869 A.1](https://www.rfc-editor.org/rfc/rfc5869#appendix-A.1)
for HKDF-SHA-256 and [RFC 8439 §2.8.2](https://www.rfc-editor.org/rfc/rfc8439#section-2.8.2)
for ChaCha20-Poly1305, including refusal of altered ciphertext.

## Which Rust ML-KEM implementation?

Keep RustCrypto as the baseline and evaluate libcrux alongside it. Both
implement the same ML-KEM-768 operation. Switching this one primitive leaves
the PSK, X25519, framing and admission requirements unchanged. The crux
feature selects the portable implementation at compile time. It also builds
RustCrypto for comparison. There is no runtime negotiation. Fresh matching
inputs gave identical public keys, ciphertexts and shared secrets, with
successful decapsulation in both directions. Both rejected the all-ones
public key. These checks complement the public decapsulation vectors.

[libcrux-ml-kem 0.0.13](https://docs.rs/libcrux-ml-kem/0.0.13/libcrux_ml_kem/)
is a Rust library. Its [proof work](https://github.com/cryspen/libcrux-proofs)
uses hax and F*. The [status at the crate revision](https://github.com/celabshq/libcrux/blob/764247886d3fdd0868e9f3af5fc8120c2debfd94/libcrux-ml-kem/proofs/verification_status.md)
calls the table approximate. For example, it reports panic freedom for all
27 generic ind_cca functions and correctness properties for 26. Some
generic sampling and serialization proofs remain incomplete. Correctness
can mean a range or arithmetic property. The table alone cannot establish
full FIPS 203 equivalence, timing behavior or coverage of the exact binary.
We reviewed that report without rerunning F*. The private key type wipes
its backing array on drop. The by-value seed and temporary copies remain
part of the erasure review. Before choosing a provider, map the compiled
paths to reproducible proof artifacts, check maintenance and independent
review, and measure on physical Android hardware.

## Provider source review

[AWS-LC](https://github.com/aws/aws-lc) is a local cryptography library
maintained by AWS and derived from BoringSSL and OpenSSL. No cloud service
or account is involved. [aws-lc-rs](https://github.com/aws/aws-lc-rs)
exposes a Rust API over native code. The [lockfile](providers/Cargo.lock)
pins the exact archives. The sampled paths below cover the non-FIPS build
and do not certify the provider or its dependencies.

* aws-lc-rs 1.19.0 and aws-lc-sys 0.47.0 record source revision
  5d496f88b40f327e28315deecc1a5a1fd1e81e95. The latter packages AWS-LC
  C and assembly, headers and build logic. The graph includes cc, cmake,
  pkg-config, filesystem helpers and libc. The Rust package count does
  not measure native code. Review target-specific compiler flags, native
  archives and CPU dispatch on each platform. See the [build results](providers.md).
* In aws-lc-rs src/kem.rs, public and private key constructors check size
  and delegate import to EVP. Decapsulation errors return Unspecified.
  Successful SharedSecret buffers zeroize on drop. The temporary Vec on
  the error path has no equivalent explicit wipe in that wrapper.
  Do not assume a failed call clears every output buffer. src/hkdf.rs
  uses drop cleanup for secret storage. src/hmac.rs verifies with
  constant-time comparison. Copies made outside these types need their
  own lifetime controls.
* The sys archive's crypto/fipsmodule/ml_kem/ml_kem.c integrates mlkem-native.
  Its configuration maps zeroization to OPENSSL_cleanse. In
  crypto/fipsmodule/kem/kem.c key cleanup releases secret storage through
  OPENSSL_free. The default path in crypto/mem.c cleanses before release.
  Custom allocators can change that assumption. Native temporary values,
  allocator overrides and generated machine code were not exhaustively reviewed.
* RustCrypto ml-kem 0.3.8 has zeroize enabled and clears private components
  on drop. The test wraps installation material, scalars, combined input,
  raw HKDF outputs, derived keys, IVs and plaintext buffers in Zeroizing.
  It wipes temporary KEM outputs and raw extraction buffers. This does not guarantee erasure of intermediate HMAC/HKDF state,
  by-value copies or registers. kem 0.3.0 uses UnwrapErr(SysRng) in its
  convenience functions. The standalone smoke probe can still panic on entropy failure.
  The handshake avoids those convenience calls. The [ML-KEM audit warning](https://docs.rs/ml-kem/latest/ml_kem/)
  remains relevant. Rust-first implementation does not remove review
  obligations for unsafe code, CPU intrinsics, system randomness or dependencies.

## Reproduction

In docs/application-transport/providers run

```sh
cargo test --locked --release --features rust
cargo test --locked --release --features aws,rust
cargo test --locked --release --features aws,crux
cargo run --locked --release --features aws,crux --example reference | cmp - draft0.txt
```

Linux passed 30, 35 and 36 tests respectively, plus the separate UDP run.
The combined suite passed 32 portable tests on
the Android 15 x86-64 emulator, including the shared draft tests. The
[Android scripts](providers.md#reproduce) also cross-link the combined
test runner for ARM64. ARM64 execution and real APK lifecycle tests remain
outstanding. Run `python3 vectors.py` only when reproducing the pinned
public sample. Compare the resulting fixture byte-for-byte.

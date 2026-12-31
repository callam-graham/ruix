# Can physical enrollment replace an ephemeral exchange?

## Decision

Keep a unique symmetric credential per installation as an authentication
option. **Do not select a permanent symmetric-only session design.** Of
the options tested, the simplest one to operate with a backup is still
a replaceable authentication credential plus fresh ephemeral PQ session
establishment. This leaves the separate silent-admission question open.

A genuinely symmetric alternative exists if we accept an important
operational change. The device and server must treat their current shared
state as irreplaceable. Once a key epoch ends, both sides must be able to
forget it. Recovery from uncertain state becomes a new in-person enrollment.
This is a plausible trade for a family, so we evaluated it separately.

## Three experiments, 2026-12-30

### 1. Same DTLS control with no ephemeral exchange

[OpenSSL loopback harness](lab/dtls.py), 4.1.1. Both endpoints explicitly
allowed and preferred PSK-only. The final ServerHello selected a PSK and
contained no key share. A matching client connected (two received trace
records). A client with no credential received one record and failed. The
same unauthenticated result held for the pure and hybrid ML-KEM groups.
Record counts are neither round trips nor a performance comparison.
Removing public-key operations did not make this configuration silent.
[RFC 8446 §4.2.9](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.9)
distinguishes the modes. A permanent PSK alone fails the recording test.

### 2. OSCORE without a handshake

[OSCORE, RFC 8613](https://www.rfc-editor.org/rfc/rfc8613.html) protects
CoAP messages with an existing security context. We exercised [aiocoap
0.4.18](https://aiocoap.readthedocs.io/en/latest/module/aiocoap.oscore.html)
using a random 32-byte secret and ChaCha20/Poly1305 per test pair. The
[lab](lab/oscore_lab.py) serializes CoAP messages in memory. No sockets,
real keys or external services are involved.

| Case | Result |
|---|---|
| Same identifiers, different secret | Protection error before delivery |
| Matching request and response | Library path and response payload recovered |
| Duplicate while receiver was running | Rejected |
| Same duplicate after clean persistence and reopen | Rejected |
| Abrupt process exit after first delivery | Next sender number was 10, skipping reserved numbers. Receiver requested a protected Echo proof before accepting a fresh retry |

The Echo exchange helps recover freshness after process loss. It does not
replace a lost secret. The test deliberately does not reactivate a copied
context. aiocoap explicitly warns against that. Its private shutdown method
is used only to make the clean close deterministic for this version.
A process exit is not power loss, disk rollback or proof of secure deletion.

The result does **not** establish silence. OSCORE handles messages after
some CoAP parsing, and [RFC 8613 §8.2](https://www.rfc-editor.org/rfc/rfc8613.html#section-8.2)
allows an error for an unknown context. CoAP acknowledgments and errors
also require review. A protected Echo after state loss is a separate case
from an unrecognized request. OSCORE alone leaves long-term keys in place.
It supplies neither a reliable media stream nor forward secrecy by rotation.
The [liboscore Rust wrapper](https://docs.rs/crate/liboscore/0.2.7)
also builds C code. No Android or Rust port was tested in this experiment.

### 3. Stateful symmetric key updates

[Key Update for OSCORE, draft 15](https://www.ietf.org/archive/id/draft-ietf-core-oscore-key-update-15.html#section-4.3)
(KUDOS) is an Internet-Draft. It distinguishes stateful forward secrecy
(FS) from a bootstrap-based no-FS mode. Its FS claim assumes the original
material was established with forward secrecy. In-person transfer can
avoid a network recording of enrollment. That alone proves nothing about
retained copies, export files or how the two endpoints erase old state.
Do not assume initial provisioning satisfies that premise. Do not allow
automatic recovery through the no-FS mode.

I ran the [cKUDOS prototype at 1fde40c](https://github.com/francislopezg/cKUDOS/tree/1fde40c77d29c0c9c5b256e82d128814e19303bb)
on isolated Linux loopback. The default Mbed TLS configuration reported
PSA_ERROR_BAD_STATE during initialization. With the bundled TinyCrypt
option, both programs reported FS mode, two context updates each and a
subsequent OSCORE exchange. Both exited zero. These were the project's
own sample endpoints and test vectors. They demonstrate functional progress,
not interoperability with another implementation or independent proof of
forward secrecy. The sample uses AES-CCM with a 128-bit key and a 64-bit
tag. It is not the proposed ruix profile. No production crypto dependency
was added.

## How to repeat

From the lab directory with Python 3.14 and OpenSSL 4.1.1, using a
disposable environment outside the tree, run

```sh
python3 dtls.py
venv=$(mktemp -d)
python3 -m venv "$venv"
"$venv/bin/pip" install 'aiocoap[oscore]==0.4.18'
"$venv/bin/python" oscore_lab.py
```

For cKUDOS use a disposable checkout of the pinned revision. From
`base/uoscore-uedhoc-3.0.5-kudos`, select TINYCRYPT instead of MBEDTLS in
`makefile_config.mk`, keeping COMPACT25519. Use a clean build per backend.
The sample Makefiles rename a bundled source file. Use a fresh checkout
and run only in a network namespace with loopback.

```sh
cd samples/linux_oscore_kudos
make -C client -j2 && make -C server -j2
unshare -Urn bash -ec '
  ip link set lo up
  timeout 30 server/build/server fs 2 oscore >server.log 2>&1 &
  pid=$!
  sleep 0.2
  timeout 25 client/build/client fs 2 oscore >client.log 2>&1
  wait "$pid"
'
grep -Ei 'mode:|context updated|Response CoAP|error|no response' client.log server.log
```

Inspect logs as well as exit status. Do not retain sample logs with real
credentials. The lab uses synthetic data exclusively.

## Operational acceptance criteria

| Event | Required behavior before deployment |
|---|---|
| Clean restart | Resume only with demonstrably current state and replay protection |
| Crash during update | Either converge safely under the documented procedure or stop. No application delivery during uncertain state |
| Old backup or cloned phone | Quarantine restored credentials. Revoke and physically re-enroll unless freshness can be proved independently |
| Lost phone or copied current state | Stop current sessions, restore independently trusted grants and replace affected secrets in person. Deterministic evolution cannot heal a copied state |
| Ruix rollback | Never roll key epochs, revocations or consumed credentials back with a generation. External mutable storage alone does not defeat a full disk restore |
| Epistle recovery | No gateway backup should contain conversation secrets. Review message encryption and device recovery separately |

Hardware-backed storage can help with extraction but does not guarantee
rollback resistance. Android's [key-use limits](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder#setMaxUsageCount(int))
can be enforced in software depending on device support. A supply of
preloaded independent secrets also leaves unused future credentials at
risk and must be replenished. At 20 session secrets per day for five
years, raw 32-byte keys take just 1,168,000 bytes per installation per
side. Selecting, consuming and irreversibly retiring them across two
failure domains is the harder problem.

The next useful evidence would be independent review of initial trust,
state persistence and erasure for the exact candidate, including a
documented fail-closed restore path. No public deployment or performance
ranking follows from these tests.

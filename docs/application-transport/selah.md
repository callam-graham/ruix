# Private Selah pilot

On 1 January 2027 two long-lived Linux clients fetched an object through
a Ruix Connect gateway from [Selah v0.1.0](https://github.com/callam-graham/selah/releases/tag/v0.1.0).
The clients represent a phone and laptop. Both ran on the development
machine alongside a separate SurrealKV witness process. The gateway and
Selah ran under separate unprivileged accounts on the physical Ruix host.
All processes and state were disposable. Deployment remains deferred.

## Reproduce

From `docs/application-transport/providers`, use the same Linux musl
build environment and pinned SSH wrapper as the [two-host test](roadmap.md#physical-trials-1-january-2027).
Use a trusted server executable and Python 3.11 or newer. The target needs
a private LAN, root SSH for setup, executable temporary storage, tar,
chroot, timeout, sha256sum and unused UIDs 65532 and 65533. Use a
dedicated test machine. The script uses the host's existing networking.
The default CA bundle comes from the development host at
`/etc/ssl/certs/ca-certificates.crt`. Supply another with `--ca` if needed.

```sh
python3 selah.py "$SSH_WRAPPER" "$EXPECTED_HOSTNAME" "$SELAH_SERVER"
```

The trial used the static x86-64 musl server. Its release archive matched
the published SHA-256
`055a114bff17c8e059e67a335a176d3159db9af88855e613eca94bfcd68612e7`.
The extracted binary had SHA-256
`d0b4f9d8126ad38d53a8ed2629b354de509c095541d67cadfa89e49e9fe732df`.
The release checksum does not independently establish build provenance.

## What runs

- The [runner](providers/selah.py) provisions independent random 32-byte
  installation secrets in private directories. Exclusive creation, mode
  0600 and file and directory sync protect the test files. Each client
  gets its own key. The gateway gets both. Only policy digests go into
  the witness directory during provisioning. The runner creates a
  disposable Selah administrator, enrolls a non-admin user and removes
  the bootstrap password file. The gateway receives the user's token.
- The [witness](providers/src/handshake/freshness/authority/two_host/pilot.rs)
  authenticates the hosts through the existing pinned SSH connection.
  A fresh owner claim binds one ordered pipe to one gateway. Requests
  and replies carry that epoch and a contiguous sequence number. The
  witness accepts bounded frames, checks the requested policy revision
  and holds one permit at a time. Only local administration can request
  retirement. The gateway checks the policy digest and waits at most
  five seconds for a reply. Missing confirmation stops the gateway.
- The [clients and gateway](providers/src/handshake/freshness/authority/two_host/pilot/peer.rs)
  use connected private UDP sockets. A one-byte readiness signal opens
  the LAN path. Both installations use distinct authenticated envelope
  headers and handshake contexts, with fresh random session IDs. Clients
  remain running across gateway and witness restarts. SSH carries setup
  and control traffic. All client application records traverse UDP.
- The [Selah adapter](providers/src/handshake/freshness/authority/two_host/pilot/media.rs)
  accesses a private Unix socket. The only permitted operations are
  sixteen consecutive 512-byte ranges of a specific object followed by a
  playback progress update and readback. The caller cannot supply a URL.
  Each operation requires a fresh witness check and the same held permit.
  Selah runs offline. The random 8 KiB file uses a movie filename so the
  scanner indexes it. This exercises byte delivery, not video decoding.

## Observations and limits

Both clients matched the independently calculated SHA-256 of the original
object. A wrong service selector stopped before range zero. A full Selah
restart preserved the non-admin session and the 60-second progress value.
After gateway and witness restart, an exact replay produced a witness
refusal and no response. Retirement during the phone stream stopped the
fifth range. The witness acknowledged retirement after permit release.
The gateway removed the retired key, retaining its fingerprint. After
another restart the phone was denied and the laptop still succeeded.
Killing the witness during the laptop stream stopped the fifth range and
terminated the gateway. Reopening the ledger refused takeover with
`WouldBlock`. The runner left the permit fenced and discarded the fixture.

The runner trusts both host administrators and the SSH launcher. The
control protocol has no independent service identity outside SSH.
Credentials are temporary files protected by OS permissions. Unlinking
does not guarantee physical erasure. Both clients share a test account
on the development host. The pilot serializes clients, uses logical record
times and a request per range, and has no UDP retransmission in this path.
A release needs separate service accounts and enrollment, a reviewed
witness identity and recovery model, resilient streaming and explicit
handling of interrupted writes. Selah's progress API sets a value.
Repeated writes can update its timestamp. No cross-session exactly-once
guarantee follows from this test. See the [proof boundary](../../crates/connect/verification/README.md#selah-dispatch).

// Isolated policy experiment. Synthetic identities, no external input or listener.
// A Unix socket pair represents the private backend after peer confirmation.
use clatter::{
    crypto::{cipher::ChaChaPoly, hash::Sha512, kem::rust_crypto_ml_kem::MlKem768},
    handshakepattern::noise_pqin_psk1,
    traits::{Handshaker, Kem},
    transportstate::TransportState,
    KeyPair, PqHandshake,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

type Handshake = PqHandshake<MlKem768, MlKem768, ChaChaPoly, Sha512>;
type Channel = TransportState<ChaChaPoly, Sha512>;
type Public = <MlKem768 as Kem>::PubKey;
type Device = KeyPair<Public, <MlKem768 as Kem>::SecretKey>;
type Installation = u64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Service {
    Selah,
    Imago,
}

#[derive(Clone, PartialEq)]
struct Grant {
    user: &'static str,
    service: Service,
    device: Public,
    psk: [u8; 32],
}

// In-memory stand-in for a separately trusted, current administrative ledger.
#[derive(Clone, PartialEq)]
struct Policy {
    revision: u64,
    grants: BTreeMap<Installation, Grant>,
}

struct Stream {
    installation: Installation,
    channel: Channel,
    backend: UnixStream,
}

// Test limits, not deployment settings. The handle stays inside the harness.
const WAIT: Duration = Duration::from_secs(5);
const MAX_PENDING: usize = 8;
const MAX_STREAMS: usize = 16;
struct Pending {
    installation: Installation,
    first: Vec<u8>,
    reply: Vec<u8>,
    expires: Instant,
    channel: Channel,
}

#[derive(Default)]
struct Gateway {
    policy: Option<Policy>,
    pending: BTreeMap<u64, Pending>,
    streams: BTreeMap<u64, Stream>,
    next: u64,
}

impl Gateway {
    fn load(&mut self, snapshot: Option<Policy>, trusted: Option<&Policy>) -> bool {
        let next = snapshot.filter(|p| Some(p) == trusted);
        let unchanged = |id: &Installation| {
            let old = self.policy.as_ref().and_then(|p| p.grants.get(id));
            old.is_some() && old == next.as_ref().and_then(|p| p.grants.get(id))
        };
        self.pending.retain(|_, p| unchanged(&p.installation));
        self.streams.retain(|_, s| unchanged(&s.installation));
        self.policy = next;
        self.policy.is_some()
    }

    fn begin(
        &mut self,
        id: Installation,
        requested: Service,
        first: &[u8],
        now: Instant,
    ) -> Option<(u64, Vec<u8>)> {
        self.pending.retain(|_, pending| pending.expires > now);
        let grant = self.policy.as_ref()?.grants.get(&id)?;
        if grant.service != requested || first.len() != 2400 {
            return None;
        }
        // A lost reply can be retried without advancing the handshake twice.
        // Keep the original deadline even on an exact duplicate.
        if let Some((handle, pending)) = self
            .pending
            .iter()
            .find(|(_, p)| p.installation == id && p.first == first)
        {
            return Some((*handle, pending.reply.clone()));
        }
        if self.pending.len() >= MAX_PENDING || self.streams.len() >= MAX_STREAMS {
            return None;
        }
        let mut server = handshake(None, &grant.psk);
        let mut buf = [0; 4096];
        let payload = server.read_message(first, &mut buf).ok()?;
        if payload != 0 || server.get_remote_static().as_ref() != Some(&grant.device) {
            return None;
        }
        let n = server.write_message(&[], &mut buf).ok()?;
        let reply = buf[..n].to_vec();
        self.next = self.next.checked_add(1)?;
        self.pending.insert(
            self.next,
            Pending {
                installation: id,
                first: first.to_vec(),
                reply: reply.clone(),
                expires: now + WAIT,
                channel: server.finalize().ok()?,
            },
        );
        Some((self.next, reply))
    }

    fn confirm(
        &mut self,
        handle: u64,
        record: &[u8],
        now: Instant,
    ) -> Option<(u64, &'static str, Service, UnixStream)> {
        let mut pending = self.pending.remove(&handle)?;
        let id = pending.installation;
        let grant = self.policy.as_ref()?.grants.get(&id)?;
        if pending.expires <= now
            || self.streams.len() >= MAX_STREAMS
            || record.len() != 16
            || pending.channel.receive(record, &mut [0; 16]).ok()? != 0
        {
            return None;
        }
        let (backend, peer) = UnixStream::pair().ok()?;
        backend.set_nonblocking(true).ok()?;
        peer.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
        self.streams.insert(
            handle,
            Stream {
                installation: id,
                channel: pending.channel,
                backend,
            },
        );
        Some((handle, grant.user, grant.service, peer))
    }

    // Candidate selectors are untrusted. The backend never sees them.
    fn connect(
        &mut self,
        id: Installation,
        requested: Service,
        first: &[u8],
        respond: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<(u64, &'static str, Service, UnixStream)> {
        let (handle, reply) = self.begin(id, requested, first, Instant::now())?;
        let record = respond(&reply)?;
        self.confirm(handle, &record, Instant::now())
    }

    fn deliver(&mut self, handle: u64, record: &[u8]) -> Option<()> {
        let stream = self.streams.get_mut(&handle)?;
        let mut buf = [0; 4096];
        if !(16..=buf.len()).contains(&record.len()) {
            return None;
        }
        let n = stream.channel.receive(record, &mut buf).ok()?;
        // No unbounded queue or blocking writer under the policy lock.
        // A short write can expose a prefix; close instead of pretending success.
        if stream.backend.write(&buf[..n]).ok() != Some(n) {
            self.streams.remove(&handle);
            return None;
        }
        Some(())
    }
}

fn handshake(device: Option<Device>, psk: &[u8; 32]) -> Handshake {
    let mut state = Handshake::new(
        noise_pqin_psk1(),
        &[],
        device.is_some(),
        device,
        None,
        None,
        None,
    )
    .unwrap();
    state.push_psk(psk);
    state
}

fn start(device: &Device, psk: &[u8; 32]) -> (Handshake, Vec<u8>) {
    let mut client = handshake(Some(device.clone()), psk);
    let mut first = vec![0; 4096];
    let n = client.write_message(&[], &mut first).unwrap();
    first.truncate(n);
    (client, first)
}

fn open(
    gateway: &mut Gateway,
    device: &Device,
    policy: &Policy,
    id: Installation,
) -> (u64, Channel, UnixStream) {
    let grant = &policy.grants[&id];
    let (mut client, first) = start(device, &grant.psk);
    let mut channel = None;
    let (handle, user, service, peer) = gateway
        .connect(id, grant.service, &first, |reply| {
            client.read_message(reply, &mut [0; 4096]).ok()?;
            let mut tx = client.finalize().ok()?;
            let confirmation = tx.send_vec(&[]).ok()?;
            channel = Some(tx);
            Some(confirmation)
        })
        .unwrap();
    assert_eq!((user, service), (grant.user, grant.service));
    (handle, channel.unwrap(), peer)
}

fn silent(gateway: &mut Gateway, id: Installation, service: Service, first: &[u8]) {
    assert!(gateway
        .connect(id, service, first, |_| panic!("unexpected reply"))
        .is_none());
}

fn run() {
    let a = MlKem768::genkey().unwrap();
    let b = MlKem768::genkey().unwrap();
    let laptop = MlKem768::genkey().unwrap();
    let policy = Policy {
        revision: 1,
        grants: BTreeMap::from([
            (
                1,
                Grant {
                    user: "alice",
                    service: Service::Selah,
                    device: a.public.clone(),
                    psk: [41; 32],
                },
            ),
            (
                2,
                Grant {
                    user: "bob",
                    service: Service::Imago,
                    device: b.public.clone(),
                    psk: [42; 32],
                },
            ),
            (
                3,
                Grant {
                    user: "alice",
                    service: Service::Selah,
                    device: laptop.public.clone(),
                    psk: [43; 32],
                },
            ),
        ]),
    };
    let mut gateway = Gateway::default();
    let (mut client, first) = start(&a, &[41; 32]);
    silent(&mut gateway, 1, Service::Selah, &first);
    assert!(gateway.load(Some(policy.clone()), Some(&policy)));
    // Both installations use the same local harness. No IP-based authority.
    silent(&mut gateway, 99, Service::Selah, &first);
    silent(&mut gateway, 1, Service::Imago, &first);
    silent(&mut gateway, 2, Service::Imago, &first);
    silent(&mut gateway, 1, Service::Selah, &start(&b, &[41; 32]).1);
    silent(&mut gateway, 1, Service::Selah, &first[..12]);
    silent(&mut gateway, 1, Service::Selah, &[0; 4097]);
    println!("No reply for missing policy, unknown ID, wrong service, secret, device or length");

    let now = Instant::now();
    let (handle, reply) = gateway.begin(1, Service::Selah, &first, now).unwrap();
    let retry = gateway
        .begin(1, Service::Selah, &first, now + Duration::from_secs(1))
        .unwrap();
    assert_eq!(retry, (handle, reply.clone()));
    assert_eq!(gateway.pending.len(), 1);
    client.read_message(&reply, &mut [0; 4096]).unwrap();
    let record = client.finalize().unwrap().send_vec(&[]).unwrap();
    assert!(gateway.confirm(handle, &record, now + WAIT).is_none());
    let (fresh, _) = gateway
        .begin(1, Service::Selah, &first, now + WAIT)
        .unwrap();
    assert!(gateway.confirm(fresh, &record, now + WAIT).is_none());
    assert!(gateway.streams.is_empty());
    println!("Retry reused the reply without extending expiry; stale confirmation refused");

    let (laptop_id, mut laptop_tx, mut laptop_peer) = open(&mut gateway, &laptop, &policy, 3);
    let (one, mut tx, mut first_peer) = open(&mut gateway, &a, &policy, 1);
    let (_, _, mut second_peer) = open(&mut gateway, &a, &policy, 1);
    let (other, mut sibling, mut sibling_peer) = open(&mut gateway, &b, &policy, 2);
    gateway
        .deliver(one, &tx.send_vec(b"song").unwrap())
        .unwrap();
    let mut buf = [0; 4];
    first_peer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"song");
    let mut current = policy.clone();
    current.revision += 1;
    current.grants.remove(&1);
    assert!(gateway.load(Some(current.clone()), Some(&current)));
    assert_eq!(first_peer.read(&mut buf).unwrap(), 0);
    assert_eq!(second_peer.read(&mut buf).unwrap(), 0);
    assert!(gateway
        .deliver(one, &tx.send_vec(b"late").unwrap())
        .is_none());
    silent(&mut gateway, 1, Service::Selah, &first);
    gateway
        .deliver(other, &sibling.send_vec(b"jpeg").unwrap())
        .unwrap();
    sibling_peer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"jpeg");
    gateway
        .deliver(laptop_id, &laptop_tx.send_vec(b"play").unwrap())
        .unwrap();
    laptop_peer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"play");
    println!("Revoked two phone streams, refused reconnect and kept laptop and Imago working");

    current.revision += 1;
    current.grants.get_mut(&3).unwrap().psk = [44; 32];
    assert!(gateway.load(Some(current.clone()), Some(&current)));
    assert_eq!(laptop_peer.read(&mut buf).unwrap(), 0);
    silent(
        &mut gateway,
        3,
        Service::Selah,
        &start(&laptop, &[43; 32]).1,
    );
    let (_, _, _replacement) = open(&mut gateway, &laptop, &current, 3);
    gateway
        .deliver(other, &sibling.send_vec(b"more").unwrap())
        .unwrap();
    sibling_peer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"more");
    println!("Credential replacement closed only the changed stream; old secret refused");

    assert!(!gateway.load(Some(current.clone()), None));
    assert_eq!(sibling_peer.read(&mut buf).unwrap(), 0);
    let mut restarted = Gateway::default();
    assert!(!restarted.load(Some(policy.clone()), Some(&current)));
    silent(&mut restarted, 1, Service::Selah, &first);
    let mut altered = policy;
    altered.revision = current.revision;
    assert!(!restarted.load(Some(altered), Some(&current)));
    assert!(restarted.load(Some(current.clone()), Some(&current)));
    silent(&mut restarted, 1, Service::Selah, &first);
    open(&mut restarted, &b, &current, 2);
    println!(
        "Failed closed on lost authority and stale or altered snapshots; current grant reopened"
    );
}

fn main() {
    run();
}

#[test]
fn offline_lifecycle() {
    run();
}

#[cfg(test)]
mod races {
    use super::*;
    use std::{
        sync::{Barrier, Mutex},
        thread,
    };

    fn fixture() -> (Device, Policy, Gateway) {
        let device = MlKem768::genkey().unwrap();
        let policy = Policy {
            revision: 1,
            grants: BTreeMap::from([(
                1,
                Grant {
                    service: Service::Selah,
                    user: "alice",
                    device: device.public.clone(),
                    psk: [41; 32],
                },
            )]),
        };
        let mut gw = Gateway::default();
        assert!(gw.load(Some(policy.clone()), Some(&policy)));
        (device, policy, gw)
    }

    #[test]
    fn revoke_while_peer_is_away() {
        let (device, policy, gw) = fixture();
        let gw = Mutex::new(gw);
        let gate = Barrier::new(2);
        thread::scope(|s| {
            s.spawn(|| {
                let (mut client, first) = start(&device, &[41; 32]);
                let (id, reply) = gw
                    .lock()
                    .unwrap()
                    .begin(1, Service::Selah, &first, Instant::now())
                    .unwrap();
                client.read_message(&reply, &mut [0; 4096]).unwrap();
                let record = client.finalize().unwrap().send_vec(&[]).unwrap();
                gate.wait();
                gate.wait();
                assert!(gw
                    .lock()
                    .unwrap()
                    .confirm(id, &record, Instant::now())
                    .is_none());
            });
            gate.wait();
            {
                let mut g = gw.lock().unwrap();
                assert_eq!(g.pending.len(), 1);
                let revoked = Policy {
                    revision: 2,
                    grants: BTreeMap::new(),
                };
                assert!(g.load(Some(revoked.clone()), Some(&revoked)));
                assert!(g.pending.is_empty());
                // Even reinstatement before the peer returns cannot revive the handle.
                let mut restored = policy.clone();
                restored.revision = 3;
                assert!(g.load(Some(restored.clone()), Some(&restored)));
            }
            gate.wait();
        });
        assert!(gw.into_inner().unwrap().streams.is_empty());
    }

    #[test]
    fn revoke_between_records() {
        let (device, policy, mut gw) = fixture();
        let (handle, mut channel, mut peer) = open(&mut gw, &device, &policy, 1);
        let gw = Mutex::new(gw);
        let gate = Barrier::new(2);
        thread::scope(|s| {
            s.spawn(|| {
                let early = channel.send_vec(b"before").unwrap();
                let late = channel.send_vec(b"after").unwrap();
                gw.lock().unwrap().deliver(handle, &early).unwrap();
                gate.wait();
                gate.wait();
                assert!(gw.lock().unwrap().deliver(handle, &late).is_none());
            });
            gate.wait();
            let revoked = Policy {
                revision: 2,
                grants: BTreeMap::new(),
            };
            assert!(gw
                .lock()
                .unwrap()
                .load(Some(revoked.clone()), Some(&revoked)));
            gate.wait();
        });
        // Already queued bytes are readable. No new bytes cross after revocation.
        let mut received = Vec::new();
        peer.read_to_end(&mut received).unwrap();
        assert_eq!(received, b"before");
    }

    #[test]
    fn retry_then_confirm_once_and_reclaim_expired_slots() {
        let (device, _, mut gw) = fixture();
        let now = Instant::now();
        let (mut client, first) = start(&device, &[41; 32]);
        let (id, _lost) = gw.begin(1, Service::Selah, &first, now).unwrap();
        let (retry, reply) = gw.begin(1, Service::Selah, &first, now).unwrap();
        assert_eq!(id, retry);
        client.read_message(&reply, &mut [0; 4096]).unwrap();
        let record = client.finalize().unwrap().send_vec(&[]).unwrap();
        let _stream = gw.confirm(retry, &record, now).unwrap();
        assert!(gw.confirm(id, &record, now).is_none());
        assert_eq!(gw.streams.len(), 1);
        for _ in 0..MAX_PENDING {
            gw.begin(1, Service::Selah, &start(&device, &[41; 32]).1, now)
                .unwrap();
        }
        assert!(gw.begin(1, Service::Selah, &first, now).is_none());
        assert_eq!(gw.pending.len(), MAX_PENDING);
        gw.begin(1, Service::Selah, &first, now + WAIT).unwrap();
        assert_eq!(gw.pending.len(), 1);
    }

    #[test]
    fn stalled_reader_cannot_block_revocation() {
        let (device, policy, mut gw) = fixture();
        let (id, mut tx, _stalled) = open(&mut gw, &device, &policy, 1);
        let (other, mut tx2, mut reader) = open(&mut gw, &device, &policy, 1);
        for _ in 0..4096 {
            if gw.deliver(id, &tx.send_vec(&[7; 4000]).unwrap()).is_none() {
                break;
            }
        }
        assert!(!gw.streams.contains_key(&id));
        gw.deliver(other, &tx2.send_vec(b"ok").unwrap()).unwrap();
        gw.load(None, None);
        let mut data = Vec::new();
        reader.read_to_end(&mut data).unwrap();
        assert_eq!(data, b"ok");
    }
}

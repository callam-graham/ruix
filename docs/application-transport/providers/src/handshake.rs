// Disposable draft tests. The optional Linux driver uses isolated loopback.
// No installed credentials or public API.
use crate::draft::{
    Session,
    wire::{self, Message},
};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
mod admission;
#[cfg(target_os = "linux")]
mod counter;
#[cfg(target_os = "linux")]
mod decisions;
mod freshness;
#[cfg(target_os = "linux")]
mod network;
mod ordered;
mod second;

trait Route {
    fn session(&self) -> u64;
    fn random_pair(&mut self, _pair: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]> {
        Err(())
    }
    fn random_ready(&mut self, _secret: &Secret, _id: [u8; 32]) -> Result<()> {
        Err(())
    }
    // A stream carrier authenticates the SYN and commits before returning M1.
    fn stream_open(&mut self, _secret: &Secret, _flight: &[u8]) -> Option<Result<Vec<u8>>> {
        None
    }
    fn opening(&mut self, secret: &Secret, packets: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]>;
    fn commit(&mut self) -> Result<()>;
    fn deliver(&mut self, server: bool, bytes: Vec<u8>) -> Result<Vec<u8>>;
}

struct Run<'a> {
    observer: &'a mut dyn FnMut(&str, &[u8]),
    route: Option<&'a mut dyn Route>,
}

mod kem;
mod records;
use kem::selected;
use records::Channel;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};
use zeroize::{Zeroize, Zeroizing};

type Secret = Zeroizing<[u8; 32]>;
type Result<T> = std::result::Result<T, ()>;

fn random<const N: usize>(
    fill: &mut impl FnMut(&mut [u8]) -> Result<()>,
) -> Result<Zeroizing<[u8; N]>> {
    let mut bytes = Zeroizing::new([0; N]);
    fill(&mut *bytes)?;
    Ok(bytes)
}

fn lp(s: &[u8]) -> Vec<u8> {
    let mut out = u16::try_from(s.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(s);
    out
}

// Fixed synthetic server, grant, generation and service. Session is varied in tests.
fn context(session: u64) -> Vec<u8> {
    let mut c = lp(b"ruix-connect/fixed/draft0");
    c.extend([2, 1]);
    c.extend([3; 16]);
    c.extend([4; 16]);
    c.extend(1u64.to_be_bytes());
    c.extend(session.to_be_bytes());
    c.extend(lp(b"selah"));
    c
}

fn extract_key(salt: &[u8], input: &[u8]) -> Secret {
    let (mut raw, _) = Hkdf::<Sha256>::extract(Some(salt), input);
    let key = Secret::new(raw.into());
    raw.as_mut_slice().zeroize();
    key
}

fn expand<const N: usize>(prk: &Secret, label: &[u8], hash: &[u8]) -> Zeroizing<[u8; N]> {
    let mut out = Zeroizing::new([0; N]);
    Hkdf::<Sha256>::from_prk(&**prk)
        .unwrap()
        .expand_multi_info(&[&lp(label), hash], &mut *out)
        .unwrap();
    out
}

struct Peer {
    state: Session,
    transcript: Sha256,
    psk: Secret,
}

impl Peer {
    fn new(client: bool, installation: &Secret, c: Vec<u8>) -> Self {
        let h = Sha256::digest(&c);
        let root = extract_key(&h, &**installation);
        Self {
            state: Session::start(client, 0, false).unwrap(),
            transcript: Sha256::new_with_prefix(c),
            psk: expand(&root, b"handshake", &h),
        }
    }
    fn extract(&mut self, kem: &[u8], scalar: Secret, point: &[u8]) -> Result<Secret> {
        let dh = Zeroizing::new(x25519(*scalar, point.try_into().map_err(|_| ())?));
        if bool::from(dh.ct_eq(&[0; 32])) {
            return Err(());
        }
        let mut ikm = Zeroizing::new([0; 64]);
        ikm[..32].copy_from_slice(kem);
        ikm[32..].copy_from_slice(&*dh);
        let hs = extract_key(&*self.psk, &*ikm);
        self.psk.zeroize();
        Ok(hs)
    }
    fn finished(&self, hs: &Secret, label: &[u8]) -> Hmac<Sha256> {
        let hash = self.transcript.clone().finalize();
        let key: Secret = expand(hs, label, &hash);
        let mut mac = Hmac::new_from_slice(&*key).unwrap();
        mac.update(&hash);
        mac
    }
    fn traffic(self, hs: Secret, client: bool) -> Channel {
        let hash = self.transcript.finalize();
        let keys = Traffic {
            client: expand(&hs, b"client traffic", &hash),
            server: expand(&hs, b"server traffic", &hash),
            client_iv: expand(&hs, b"client iv", &hash),
            server_iv: expand(&hs, b"server iv", &hash),
        };
        Channel::new(self.state, client, hash.into(), keys)
    }
}

struct Traffic {
    client: Secret,
    server: Secret,
    client_iv: Zeroizing<[u8; 12]>,
    server_iv: Zeroizing<[u8; 12]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Credential,
    Context,
    InnerPsk,
    InnerContext,
    Flip(u8),
    ZeroPoint,
    Revoke,
}

// The receivers only see serialized bytes. Hash the exact encoding once on
// each side and check Finished before the receive transition commits.
fn transfer(
    from: &mut Peer,
    to: &mut Peer,
    kind: u8,
    body: &[u8],
    check: Option<Hmac<Sha256>>,
    fault: Fault,
    run: &mut Run,
) -> Result<Vec<u8>> {
    let bytes = send(from, kind, body, fault)?;
    (run.observer)(
        match kind {
            2 => "M2",
            3 => "M3",
            4 => "M4",
            _ => unreachable!(),
        },
        &bytes,
    );
    let bytes = match run.route.as_mut() {
        Some(route) => route.deliver(kind != 3, bytes)?,
        None => bytes,
    };
    receive(to, kind, bytes, check, fault)
}

fn send(from: &mut Peer, kind: u8, body: &[u8], fault: Fault) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if !wire::send(
        &mut from.state,
        kind.into(),
        true,
        &Message::Flight { kind, body },
        &mut bytes,
    ) {
        return Err(());
    }
    from.transcript.update(&bytes);
    if fault == Fault::Flip(kind) {
        bytes[if kind <= 2 { 35 } else { 3 }] ^= 1;
    }
    if kind == 1 && fault == Fault::ZeroPoint {
        bytes[1219..].fill(0);
    }
    Ok(bytes)
}

fn receive(
    to: &mut Peer,
    kind: u8,
    mut bytes: Vec<u8>,
    check: Option<Hmac<Sha256>>,
    fault: Fault,
) -> Result<Vec<u8>> {
    let mut scratch = [0; 16384];
    let mut stream = bytes.as_slice();
    let current = !(kind == 4 && fault == Fault::Revoke);
    if !wire::receive(
        &mut to.state,
        kind.into(),
        current,
        &mut stream,
        &mut scratch,
        |message| {
            let Message::Flight {
                kind: received,
                body,
            } = message
            else {
                return false;
            };
            if *received != kind {
                return false;
            }
            match check {
                Some(mac) => mac.verify_slice(body).is_ok(),
                None => kind <= 2,
            }
        },
    ) || !stream.is_empty()
    {
        return Err(());
    }
    to.transcript.update(&bytes);
    Ok(bytes.split_off(3))
}

fn exchange(fault: Fault) -> Result<(Channel, Channel)> {
    exchange_with(fault, |bytes| getrandom::fill(bytes).map_err(|_| ()))
}

fn exchange_with(
    fault: Fault,
    fill: impl FnMut(&mut [u8]) -> Result<()>,
) -> Result<(Channel, Channel)> {
    observed(fault, fill, |_, _| {})
}

// Only the public known-answer test supplies an observer.
fn observed(
    fault: Fault,
    mut fill: impl FnMut(&mut [u8]) -> Result<()>,
    mut check_vector: impl FnMut(&str, &[u8]),
) -> Result<(Channel, Channel)> {
    execute(
        fault,
        &mut fill,
        &mut Run {
            observer: &mut check_vector,
            route: None,
        },
    )
}

fn execute(
    fault: Fault,
    mut fill: impl FnMut(&mut [u8]) -> Result<()>,
    run: &mut Run,
) -> Result<(Channel, Channel)> {
    profile(fault, &mut fill, run, None)
}

struct RandomOpening<'a> {
    id: [u8; 32],
    commit: &'a mut dyn FnMut([u8; 32]) -> bool,
}

fn profile(
    fault: Fault,
    mut fill: impl FnMut(&mut [u8]) -> Result<()>,
    run: &mut Run,
    opening_policy: Option<RandomOpening<'_>>,
) -> Result<(Channel, Channel)> {
    let session = if opening_policy.is_some() {
        1
    } else {
        run.route.as_ref().map_or(1, |r| r.session())
    };
    let secret = random(&mut fill)?;
    let mut client = Peer::new(
        true,
        &secret,
        opening_policy
            .as_ref()
            .map_or_else(|| context(session), |p| second::context(p.id)),
    );
    (run.observer)("psk", &*client.psk);
    let (dk, ek) = selected::generate(&random(&mut fill)?);
    let x = random(&mut fill)?;
    let mut m1 = random::<32>(&mut fill)?.to_vec();
    m1.extend_from_slice(&ek);
    m1.extend(x25519(*x, X25519_BASEPOINT_BYTES));
    let opening = send(&mut client, 1, &m1, fault)?;
    (run.observer)("M1", &opening);
    let stream = if opening_policy.is_some() {
        None
    } else {
        run.route
            .as_mut()
            .and_then(|route| route.stream_open(&secret, &opening))
    };
    let wrong = if fault == Fault::Credential {
        Some(random(&mut fill)?)
    } else {
        None
    };
    let other = wrong.as_ref().unwrap_or(&secret);
    let mut server_context = context(if fault == Fault::InnerContext {
        2
    } else {
        session
    });
    let bytes = if let Some(policy) = opening_policy {
        let packets = second::packets(&secret, policy.id, &opening);
        (run.observer)("packet1", &packets[0]);
        (run.observer)("packet2", &packets[1]);
        let packets = match run.route.as_mut() {
            Some(route) => route.random_pair(packets)?,
            None => packets,
        };
        let (id, flight) = second::admit(other, &packets, policy.commit)?;
        if id != policy.id {
            return Err(());
        }
        if let Some(route) = run.route.as_mut() {
            route.random_ready(other, id)?;
        }
        server_context = second::context(id);
        flight
    } else if let Some(result) = stream {
        result?
    } else {
        let client_key = &secret;
        let [a, b] = admission::packets(client_key, session, &opening);
        (run.observer)("packet1", &a);
        (run.observer)("packet2", &b);
        let [a, b] = match run.route.as_mut() {
            Some(route) => route.opening(client_key, [a, b])?,
            None => [a, b],
        };
        let mut gate = admission::Gate {
            floor: 0,
            session: if fault == Fault::Context { 2 } else { session },
            current: true,
        };
        gate.admit(other, [&a, &b], |bytes| {
            if let Some(route) = run.route.as_mut() {
                route.commit()?;
            }
            Ok(bytes)
        })?
    };
    let mut server = Peer::new(false, other, server_context);
    if fault == Fault::InnerPsk {
        server.psk[0] ^= 1;
    }
    let first = receive(&mut server, 1, bytes, None, fault)?;
    drop(wrong);
    drop(secret);
    let (ct, ss) = selected::encapsulate(&first[32..1216], &random(&mut fill)?)?;
    let y = random(&mut fill)?;
    let mut m2 = random::<32>(&mut fill)?.to_vec();
    m2.extend_from_slice(ct.as_slice());
    m2.extend(x25519(*y, X25519_BASEPOINT_BYTES));
    let sh = server.extract(ss.as_slice(), y, &first[1216..]);
    drop(ss);
    let sh = sh?;
    (run.observer)("hs", &*sh);
    let second = transfer(&mut server, &mut client, 2, &m2, None, fault, run)?;
    (run.observer)("T2", &client.transcript.clone().finalize());
    let ss = selected::decapsulate(dk, &second[32..1120])?;
    let ch = client.extract(ss.as_slice(), x, &second[1120..]);
    drop(ss);
    let ch = ch?;
    let m3 = client
        .finished(&ch, b"client finished")
        .finalize()
        .into_bytes();
    let check = server.finished(&sh, b"client finished");
    transfer(&mut client, &mut server, 3, &m3, Some(check), fault, run)?;
    (run.observer)("T3", &server.transcript.clone().finalize());
    let m4 = server
        .finished(&sh, b"server finished")
        .finalize()
        .into_bytes();
    let check = client.finished(&ch, b"server finished");
    transfer(&mut server, &mut client, 4, &m4, Some(check), fault, run)?;
    (run.observer)("T4", &client.transcript.clone().finalize());
    Ok((client.traffic(ch, true), server.traffic(sh, false)))
}

#[test]
fn complete_exchange() {
    let (a, b) = exchange(Fault::None).unwrap();
    let (a, b) = (a.keys.unwrap(), b.keys.unwrap());
    assert!(a.client == b.client && a.server == b.server && a.client != a.server);
    assert!(a.client_iv == b.client_iv && a.server_iv == b.server_iv && a.client_iv != a.server_iv);
}

#[test]
fn no_traffic_material_on_failure() {
    for fault in [
        Fault::Credential,
        Fault::Context,
        Fault::InnerPsk,
        Fault::InnerContext,
        Fault::Flip(1),
        Fault::Flip(2),
        Fault::Flip(3),
        Fault::Flip(4),
        Fault::ZeroPoint,
        Fault::Revoke,
    ] {
        assert!(exchange(fault).is_err());
    }
}

#[test]
fn every_entropy_failure_stops_exchange() {
    let mut draws = 0;
    exchange_with(Fault::None, |buf| {
        draws += 1;
        getrandom::fill(buf).map_err(|_| ())
    })
    .unwrap();
    assert_eq!(draws, 7);
    for fail in 1..=draws {
        let mut count = 0;
        let result = exchange_with(Fault::None, |buf| {
            count += 1;
            if count == fail {
                buf[0] = 1;
                return Err(());
            }
            getrandom::fill(buf).map_err(|_| ())
        });
        assert!(result.is_err());
        assert_eq!(count, fail);
    }
}

// Public inputs and expected bytes only. Never print actual secret values.
#[test]
fn draft_zero_known_answer() {
    known_answer(include_str!("../draft0.txt"), None);
}
#[test]
fn draft_one_known_answer() {
    let mut ledger = std::collections::BTreeSet::new();
    known_answer(
        include_str!("../draft1.txt"),
        Some(RandomOpening {
            id: [8; 32],
            commit: &mut |id| ledger.insert(id),
        }),
    );
    assert_eq!(ledger.into_iter().collect::<Vec<_>>(), [[8; 32]]);
}
fn known_answer(vector: &str, policy: Option<RandomOpening<'_>>) {
    let mut lines = vector.lines();
    let mut check = |label: &str, actual: &[u8]| {
        let (name, hex) = lines.next().unwrap().split_once(' ').unwrap();
        assert_eq!(name, label);
        assert_eq!(hex.len(), actual.len() * 2);
        for (i, byte) in actual.iter().enumerate() {
            assert!(
                *byte == u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap(),
                "{name} byte {i}"
            );
        }
    };
    let mut draw = 0;
    let (client, server) = profile(
        Fault::None,
        |buf| {
            draw += 1;
            buf.fill(draw);
            Ok(())
        },
        &mut Run {
            observer: &mut check,
            route: None,
        },
        policy,
    )
    .unwrap();
    assert_eq!(draw, 7);
    for (name, mut peer) in [("client", client), ("server", server)] {
        let keys = peer.keys.as_ref().unwrap();
        let (key, iv) = if name == "client" {
            (&keys.client, &keys.client_iv)
        } else {
            (&keys.server, &keys.server_iv)
        };
        check(&format!("{name}_key"), &**key);
        check(&format!("{name}_iv"), &**iv);
        for (seq, data) in [Some(b"selah".as_slice()), Some(b"second".as_slice()), None]
            .into_iter()
            .enumerate()
        {
            check(&format!("{name}_{seq}"), &peer.seal(5, true, data).unwrap());
        }
    }
    assert!(lines.next().is_none());
}

#[test]
fn denied_opening_never_draws_server_coins() {
    for fault in [Fault::Credential, Fault::Context] {
        let mut draws = 0;
        let outcome = exchange_with(fault, |b| {
            draws += 1;
            b.fill(draws);
            Ok(())
        });
        assert!(outcome.is_err());
        // Wrong credential consumes one extra draw to simulate provisioning.
        assert_eq!(draws, if fault == Fault::Credential { 5 } else { 4 });
    }
}

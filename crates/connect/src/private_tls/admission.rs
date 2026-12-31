// Local harness only. A frame is a value passed in memory, not a wire format.
// The client side captures a real TLS record. The first record must pass admission.
use super::*;
use crate::{Client, Credential, Installation, Registry};
use openssl::{hash::MessageDigest, memcmp, pkey::PKey, sign::Signer};
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};

include!("decision.rs");
macro_rules! executable {
    ($item:item) => {
        $item
    };
}
admission!(executable);

const ID: Installation = Installation([1; 16]);
const SERVICE: &str = "selah";
// Test fixtures only. Independent from the TLS PSK.
const OUTER: [u8; 32] = [42; 32];

struct Frame {
    counter: u64,
    record: Vec<u8>,
    tag: [u8; 32],
}

fn authenticate(
    key: &[u8; 32],
    id: Installation,
    service: &str,
    counter: u64,
    record: &[u8],
) -> io::Result<[u8; 32]> {
    let key = PKey::hmac(key)?;
    let mut mac = Signer::new(MessageDigest::sha256(), &key)?;
    mac.update(b"ruix-connect/lab/client-first-record/v1")?;
    mac.update(&id.0)?;
    mac.update(&(service.len() as u64).to_be_bytes())?;
    mac.update(service.as_bytes())?;
    mac.update(&counter.to_be_bytes())?;
    mac.update(record)?;
    let mut tag = [0; 32];
    if mac.sign(&mut tag)? != tag.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(tag)
}

// One shared state per offline admission key. The lab never reloads keys.
struct Gate {
    key: [u8; 32],
    last: Mutex<u64>,
}

impl Gate {
    fn new(key: [u8; 32]) -> Self {
        Self {
            key,
            last: Mutex::new(0),
        }
    }

    fn admit(&self, id: Installation, service: &str, frame: &Frame) -> io::Result<bool> {
        let size = frame.record.len();
        if !(1..=4096).contains(&size) {
            return Ok(false);
        }
        let expected = authenticate(&self.key, id, service, frame.counter, &frame.record)?;
        let valid = memcmp::eq(&expected, &frame.tag);
        let mut last = self.last.lock().unwrap();
        let next = advance(valid, *last, frame.counter, size);
        let accepted = next > *last;
        *last = next;
        Ok(accepted)
    }
}

// Registry checks service and current grant before calling this.
struct Inbound<'a> {
    gate: &'a Gate,
    frame: Frame,
    relay: DuplexStream,
    client: &'a mut DuplexStream,
    server: PrivateTls,
}

impl Adapter for Inbound<'_> {
    type Stream = SslStream<DuplexStream>;

    fn admit(&mut self, grant: Enrollment<'_>) -> io::Result<bool> {
        self.gate
            .admit(grant.installation(), grant.service(), &self.frame)
    }

    async fn establish(mut self, grant: Enrollment<'_>) -> io::Result<Outcome<Self::Stream>> {
        self.relay.write_all(&self.frame.record).await?;
        tokio::select! {
            result = self.server.establish(grant) => result,
            _ = copy_bidirectional(self.client, &mut self.relay) => Ok(Outcome::Rejected),
        }
    }
}

fn credential() -> Credential {
    Credential::new([2; 16], 1, ID, SERVICE.into(), [7; 32]).unwrap()
}

fn frame(counter: u64, record: Vec<u8>) -> Frame {
    let tag = authenticate(&OUTER, ID, SERVICE, counter, &record).unwrap();
    Frame {
        counter,
        record,
        tag,
    }
}

#[tokio::test]
async fn authenticated_first_record_reaches_tls() {
    handshake(7, true).await;
    // A valid outer credential alone cannot authorize application access.
    handshake(8, false).await;
}

async fn handshake(inner: u8, success: bool) {
    let registry = Registry::ephemeral([2; 16], 1.try_into().unwrap());
    registry.grant(credential(), "alice".into()).unwrap();
    let gate = Gate::new(OUTER);
    let (outbound, front) = pair();
    let client = Client::new(Credential::new([2; 16], 1, ID, SERVICE.into(), [inner; 32]).unwrap());
    let (connected, served) = tokio::join!(client.connect(outbound), async {
        let mut front = front;
        // This framing work belongs to the simulated sender only.
        let mut header = [0; 5];
        front.io.read_exact(&mut header).await.unwrap();
        let len = u16::from_be_bytes([header[3], header[4]]) as usize;
        assert!(len + header.len() <= 4096);
        let mut record = header.to_vec();
        record.resize(5 + len, 0);
        front.io.read_exact(&mut record[5..]).await.unwrap();
        let (back, server) = pair();
        let inbound = Inbound {
            gate: &gate,
            frame: frame(1, record),
            relay: back.io,
            client: &mut front.io,
            server,
        };
        registry
            .serve(ID, SERVICE, inbound, async |identity, _| {
                assert!(success);
                assert_eq!(identity.user, "alice");
                Ok(())
            })
            .await
    });
    assert_eq!(connected.is_ok(), success);
    assert_eq!(served.is_ok(), success);
    if !success {
        assert_eq!(served.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    assert_eq!(*gate.last.lock().unwrap(), 1);
}

#[tokio::test]
async fn rejection_leaves_no_tls_bytes() {
    let registry = Registry::ephemeral([2; 16], 1.try_into().unwrap());
    registry.grant(credential(), "alice".into()).unwrap();
    let gate = Gate::new(OUTER);
    assert!(gate.admit(ID, SERVICE, &frame(5, vec![1])).unwrap());
    let mut altered = frame(6, vec![1]);
    altered.record[0] ^= 1;
    let mut wrong = frame(u64::MAX, vec![1]);
    wrong.tag = authenticate(&[8; 32], ID, SERVICE, wrong.counter, &wrong.record).unwrap();
    for (id, service, candidate) in [
        (ID, SERVICE, wrong),
        (ID, SERVICE, altered),
        (ID, SERVICE, frame(6, vec![])),
        (ID, SERVICE, frame(6, vec![1; 4097])),
        (ID, SERVICE, frame(5, vec![1])),
        (ID, SERVICE, frame(4, vec![1])),
        (ID, "imago", frame(6, vec![1])),
        (Installation([2; 16]), SERVICE, frame(6, vec![1])),
    ] {
        assert_silent(&registry, &gate, id, service, candidate).await;
    }
    registry.revoke(ID).await.unwrap();
    assert_silent(&registry, &gate, ID, SERVICE, frame(6, vec![1])).await;
}

async fn assert_silent(
    registry: &Registry,
    gate: &Gate,
    id: Installation,
    service: &str,
    candidate: Frame,
) {
    let (mut probe, mut front) = pair();
    let (back, server) = pair();
    let inbound = Inbound {
        gate,
        frame: candidate,
        relay: back.io,
        client: &mut front.io,
        server,
    };
    let error = registry
        .serve(id, service, inbound, async |_, _| panic!("dispatch"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    drop(front);
    assert_eq!(probe.io.read(&mut [0]).await.unwrap(), 0);
    assert_eq!(*gate.last.lock().unwrap(), 5);
}

#[test]
fn duplicate_race_and_counter_exhaustion() {
    let gate = Gate::new(OUTER);
    let packet = frame(u64::MAX, vec![1; 4096]);
    assert!(!gate.admit(ID, "imago", &packet).unwrap());
    assert!(!gate.admit(Installation([2; 16]), SERVICE, &packet).unwrap());
    std::thread::scope(|scope| {
        let attempt = || gate.admit(ID, SERVICE, &packet).unwrap();
        let first = scope.spawn(attempt);
        let second = scope.spawn(attempt);
        assert_ne!(first.join().unwrap(), second.join().unwrap());
    });
    assert!(!gate.admit(ID, SERVICE, &frame(0, vec![1])).unwrap());
}

#[cfg(target_os = "linux")]
mod udp;

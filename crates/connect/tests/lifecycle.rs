//! Local policy checks only. This adapter never authenticates real clients.
use ruix_connect::{
    Client, Credential, Installation, Registry,
    adapter::{Adapter, Enrollment, Outcome},
};
use std::{
    future::pending,
    io::{self, ErrorKind},
    sync::Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    sync::oneshot,
};

const PHONE: Installation = Installation([1; 16]);
const LAPTOP: Installation = Installation([2; 16]);

fn credential(id: Installation) -> Credential {
    Credential::new(id, "selah".into(), [42; 32]).unwrap()
}

enum Fixture {
    Ready(DuplexStream),
    Refused,
    Stall(oneshot::Sender<()>),
    MustNotRun,
}

impl Adapter for Fixture {
    type Stream = DuplexStream;

    async fn establish(self, grant: Enrollment<'_>) -> io::Result<Outcome<DuplexStream>> {
        assert_eq!(grant.service(), "selah");
        assert_eq!(grant.psk(), &[42; 32]);
        match self {
            Self::Ready(stream) => Ok(Outcome::ExternalPskWithFreshX25519MlKem768(stream)),
            Self::Refused => Ok(Outcome::Rejected),
            Self::Stall(signal) => {
                let _ = signal.send(());
                pending().await
            }
            Self::MustNotRun => panic!("ungranted peer reached the adapter"),
        }
    }
}

fn registry(n: usize) -> Arc<Registry> {
    let r = Arc::new(Registry::new(n.try_into().unwrap()));
    for id in [PHONE, LAPTOP] {
        r.grant(credential(id), "alice".into()).unwrap();
    }
    r
}

async fn unreachable_handler(_: &ruix_connect::Identity, _: &mut DuplexStream) -> io::Result<()> {
    panic!("application received an unverified stream")
}

#[test]
fn reject_empty_grants_and_placeholder_keys() {
    assert!(Credential::new(PHONE, "".into(), [42; 32]).is_err());
    assert!(Credential::new(PHONE, "selah".into(), [0; 32]).is_err());
    assert!(registry(1).grant(credential(PHONE), " ".into()).is_err());
}

#[tokio::test]
async fn deny_before_adapter_or_application() {
    let r = registry(2);
    for (id, service) in [(PHONE, "imago"), (Installation([9; 16]), "selah")] {
        assert_eq!(
            r.serve(id, service, Fixture::MustNotRun, unreachable_handler)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::PermissionDenied
        );
    }
    assert_eq!(
        r.serve(PHONE, "selah", Fixture::Refused, unreachable_handler)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert!(
        Client::new(credential(PHONE))
            .connect(Fixture::Refused)
            .await
            .is_err()
    );
}

#[tokio::test(start_paused = true)]
async fn pending_timeout_releases_capacity() {
    let r = registry(1);
    let (tx, _rx) = oneshot::channel();
    assert_eq!(
        r.serve(PHONE, "selah", Fixture::Stall(tx), unreachable_handler)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::TimedOut
    );
    assert_eq!(
        r.serve(LAPTOP, "selah", Fixture::Refused, unreachable_handler)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
}

#[tokio::test]
async fn replacing_a_grant_cancels_pending_handshakes() {
    let r = registry(1);
    let (tx, rx) = oneshot::channel();
    let server = r.clone();
    let task = tokio::spawn(async move {
        server
            .serve(PHONE, "selah", Fixture::Stall(tx), unreachable_handler)
            .await
    });
    rx.await.unwrap();
    assert_eq!(
        r.serve(LAPTOP, "selah", Fixture::MustNotRun, unreachable_handler)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::WouldBlock
    );
    r.grant(credential(PHONE), "bob".into()).unwrap();
    assert_eq!(
        task.await.unwrap().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

async fn echo(
    r: Arc<Registry>,
    id: Installation,
) -> (DuplexStream, tokio::task::JoinHandle<io::Result<()>>) {
    let (local, remote) = duplex(64);
    let task = tokio::spawn(async move {
        r.serve(
            id,
            "selah",
            Fixture::Ready(remote),
            async |identity, stream| {
                assert_eq!(identity.user, "alice");
                assert_eq!(identity.installation, id);
                assert_eq!(identity.service, "selah");
                loop {
                    let byte = stream.read_u8().await?;
                    stream.write_u8(byte).await?;
                }
            },
        )
        .await
    });
    let mut peer = Client::new(credential(id))
        .connect(Fixture::Ready(local))
        .await
        .unwrap();
    peer.write_u8(7).await.unwrap();
    assert_eq!(peer.read_u8().await.unwrap(), 7);
    (peer, task)
}

#[tokio::test]
async fn revoke_all_phone_streams_but_keep_laptop_until_invalidation() {
    let r = registry(3);
    let one = echo(r.clone(), PHONE).await;
    let two = echo(r.clone(), PHONE).await;
    let (mut laptop, task) = echo(r.clone(), LAPTOP).await;
    assert!(r.revoke(PHONE));
    for (mut peer, task) in [one, two] {
        assert_eq!(
            task.await.unwrap().unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(peer.read(&mut [0]).await.unwrap(), 0);
    }
    assert!(
        r.serve(PHONE, "selah", Fixture::MustNotRun, unreachable_handler)
            .await
            .is_err()
    );
    laptop.write_u8(8).await.unwrap();
    assert_eq!(laptop.read_u8().await.unwrap(), 8);
    r.invalidate();
    assert!(task.await.unwrap().is_err());
    assert_eq!(laptop.read(&mut [0]).await.unwrap(), 0);
    assert!(
        r.serve(LAPTOP, "selah", Fixture::MustNotRun, unreachable_handler)
            .await
            .is_err()
    );
}

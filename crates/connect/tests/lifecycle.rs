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

fn id_key(id: Installation) -> [u8; 32] {
    [id.0[0]; 32]
}

fn credential(id: Installation) -> Credential {
    Credential::new([2; 16], 1, id, "selah".into(), id_key(id)).unwrap()
}

enum Fixture {
    Ready(DuplexStream),
    Delayed(oneshot::Receiver<DuplexStream>),
    Refused,
    BadOpening,
    Stall(oneshot::Sender<()>),
    MustNotRun,
}

impl Adapter for Fixture {
    type Stream = DuplexStream;

    fn admit(&mut self, _: Enrollment<'_>) -> io::Result<bool> {
        Ok(!matches!(self, Self::BadOpening))
    }

    async fn establish(self, grant: Enrollment<'_>) -> io::Result<Outcome<DuplexStream>> {
        assert_eq!(grant.service(), "selah");
        assert_eq!(grant.psk(), &id_key(grant.installation()));
        match self {
            Self::Ready(stream) => Ok(Outcome::ExternalPskWithFreshX25519MlKem768(stream)),
            Self::Delayed(ready) => Ok(Outcome::ExternalPskWithFreshX25519MlKem768(
                ready.await.unwrap(),
            )),
            Self::Refused => Ok(Outcome::Rejected),
            Self::Stall(signal) => {
                let _ = signal.send(());
                pending().await
            }
            Self::BadOpening | Self::MustNotRun => panic!("ungranted peer reached the adapter"),
        }
    }
}

fn registry(n: usize) -> Arc<Registry> {
    let r = Arc::new(Registry::ephemeral([2; 16], n.try_into().unwrap()));
    for id in [PHONE, LAPTOP] {
        r.grant(credential(id), "alice".into()).unwrap();
    }
    r
}

async fn unreachable_handler(
    _: &ruix_connect::Identity,
    _: &mut ruix_connect::SessionStream<DuplexStream>,
) -> io::Result<()> {
    panic!("application received an unverified stream")
}

#[test]
fn reject_empty_grants_and_placeholder_keys() {
    for service in ["a\0b", &"a".repeat(65), "  "] {
        assert!(Credential::new([2; 16], 1, PHONE, service.into(), [42; 32]).is_err());
    }
    assert!(Credential::new([2; 16], 0, PHONE, "selah".into(), [42; 32]).is_err());
    assert!(Credential::new([2; 16], 1, PHONE, "".into(), [42; 32]).is_err());
    assert!(Credential::new([2; 16], 1, PHONE, "selah".into(), [0; 32]).is_err());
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
    r.rotate(
        PHONE,
        Credential::new([2; 16], 2, Installation([3; 16]), "selah".into(), [3; 32]).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        task.await.unwrap().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

async fn echo(
    r: Arc<Registry>,
    id: Installation,
) -> (
    ruix_connect::SessionStream<DuplexStream>,
    tokio::task::JoinHandle<io::Result<()>>,
) {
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
async fn revoke_phone_but_keep_laptop_until_invalidation() {
    let r = registry(3);
    let one = echo(r.clone(), PHONE).await;
    assert_eq!(
        r.serve(PHONE, "selah", Fixture::MustNotRun, unreachable_handler)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::WouldBlock
    );
    let (mut laptop, task) = echo(r.clone(), LAPTOP).await;
    r.revoke(PHONE).await.unwrap();
    {
        let (mut peer, task) = one;
        assert!(task.is_finished());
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
    r.invalidate().await;
    assert!(task.await.unwrap().is_err());
    assert_eq!(laptop.read(&mut [0]).await.unwrap(), 0);
    assert!(
        r.serve(LAPTOP, "selah", Fixture::MustNotRun, unreachable_handler)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn reject_reassignment_and_reuse_even_after_retirement() {
    let r = registry(2);
    let next = Installation([3; 16]);
    let candidate = |id, generation, key| {
        Credential::new([2; 16], generation, id, "selah".into(), [key; 32]).unwrap()
    };
    for bad in [
        candidate(PHONE, 2, 3),
        candidate(next, 1, 3),
        candidate(next, 2, 1),
        candidate(next, 2, 2),
        Credential::new([9; 16], 2, next, "selah".into(), [3; 32]).unwrap(),
        Credential::new([2; 16], 2, next, "imago".into(), [3; 32]).unwrap(),
    ] {
        assert!(r.rotate(PHONE, bad).await.is_err());
    }
    assert!(r.grant(candidate(PHONE, 2, 3), "bob".into()).is_err());
    r.rotate(PHONE, candidate(next, 2, 3)).await.unwrap();
    assert!(r.grant(candidate(PHONE, 3, 4), "bob".into()).is_err());
    assert!(
        r.grant(candidate(Installation([4; 16]), 3, 1), "bob".into())
            .is_err()
    );
    let (_, stream) = duplex(1);
    r.serve(next, "selah", Fixture::Ready(stream), async |who, _| {
        assert_eq!(
            (who.user.as_str(), who.generation, who.server),
            ("alice", 2, [2; 16])
        );
        Ok(())
    })
    .await
    .unwrap();
    r.invalidate().await;
    assert!(r.grant(credential(PHONE), "alice".into()).is_err());
}

#[tokio::test]
async fn admission_precedes_global_capacity_and_aborting_releases_it() {
    let r = registry(100);
    let mut tasks = Vec::new();
    for i in 1..=33 {
        let id = Installation([i; 16]);
        if i > 2 {
            r.grant(credential(id), "alice".into()).unwrap();
        }
        if i == 33 {
            for (attempt, kind) in [
                (Fixture::BadOpening, ErrorKind::PermissionDenied),
                (Fixture::MustNotRun, ErrorKind::WouldBlock),
            ] {
                assert_eq!(
                    r.serve(id, "selah", attempt, unreachable_handler)
                        .await
                        .unwrap_err()
                        .kind(),
                    kind
                );
            }
            break;
        }
        let server = r.clone();
        let (tx, rx) = oneshot::channel();
        tasks.push(tokio::spawn(async move {
            server
                .serve(id, "selah", Fixture::Stall(tx), unreachable_handler)
                .await
        }));
        rx.await.unwrap();
        assert_eq!(
            r.serve(id, "selah", Fixture::MustNotRun, unreachable_handler)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
    }
    let first = tasks.remove(0);
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    let (_, stream) = duplex(1);
    r.serve(PHONE, "selah", Fixture::Ready(stream), async |_, _| Ok(()))
        .await
        .unwrap();
    r.invalidate().await;
    for task in tasks {
        assert_eq!(
            task.await.unwrap().unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }
}

#[tokio::test]
async fn revocation_drains_backpressured_handler_before_acknowledgement() {
    let r = registry(1);
    let server = r.clone();
    let (mut peer, stream) = duplex(1);
    let (started, ready) = oneshot::channel();
    let (guard, mut dropped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        server
            .serve(
                PHONE,
                "selah",
                Fixture::Ready(stream),
                async move |_, stream| {
                    let _guard = guard;
                    stream.write_u8(1).await?;
                    started.send(()).unwrap();
                    stream.write_u8(2).await
                },
            )
            .await
    });
    ready.await.unwrap();
    r.revoke(PHONE).await.unwrap();
    assert_eq!(
        dropped.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    );
    assert_eq!(peer.read_u8().await.unwrap(), 1);
    assert_eq!(peer.read(&mut [0]).await.unwrap(), 0);
    assert_eq!(
        task.await.unwrap().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[tokio::test(start_paused = true)]
async fn idle_close_and_lifetime_expire_without_peer_input() {
    use tokio::time::{Duration, Instant, sleep};
    let r = registry(1);
    for seconds in [60, 5, 3600] {
        let start = Instant::now();
        let (_peer, stream) = duplex(128);
        let err = r
            .serve(PHONE, "selah", Fixture::Ready(stream), async |_, stream| {
                match seconds {
                    5 => stream.shutdown().await?,
                    3600 => loop {
                        sleep(Duration::from_secs(59)).await;
                        stream.write_u8(1).await?;
                    },
                    _ => {
                        sleep(Duration::from_secs(59)).await;
                        stream.flush().await?;
                        stream.write_all(&[]).await?;
                    }
                }
                pending().await
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert_eq!(start.elapsed(), Duration::from_secs(seconds));
    }
}

#[tokio::test(start_paused = true)]
async fn client_timer_expires_pending_read_and_rejects_late_write() {
    let (_peer, stream) = duplex(1);
    let mut client = Client::new(credential(PHONE))
        .connect(Fixture::Ready(stream))
        .await
        .unwrap();
    assert_eq!(
        client.read_u8().await.unwrap_err().kind(),
        ErrorKind::TimedOut
    );
    assert_eq!(
        client.write_u8(1).await.unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}

#[tokio::test]
async fn invalidation_waits_for_a_concurrently_retiring_attempt() {
    let r = registry(1);
    let (tx, rx) = oneshot::channel();
    let mut attempt = Box::pin(r.serve(PHONE, "selah", Fixture::Stall(tx), unreachable_handler));
    tokio::select! {
        biased;
        _ = &mut attempt => panic!("handshake unexpectedly completed"),
        started = rx => started.unwrap(),
    }
    let mut revoke = std::pin::pin!(r.revoke(PHONE));
    let mut invalidate = std::pin::pin!(r.invalidate());
    tokio::select! {
        biased;
        _ = &mut revoke => panic!("retirement acknowledged before handshake drop"),
        _ = &mut invalidate => panic!("invalidation skipped a retiring handshake"),
        _ = std::future::ready(()) => (),
    }
    drop(attempt);
    revoke.await.unwrap();
    invalidate.await;
}

#[tokio::test]
async fn ready_handler_observes_revocation_before_next_write() {
    let r = registry(1);
    let (mut peer, stream) = duplex(4);
    let mut revoke = std::pin::pin!(r.revoke(PHONE));
    let result = r
        .serve(PHONE, "selah", Fixture::Ready(stream), async |_, stream| {
            stream.write_u8(1).await?;
            // Initiate cancellation inside the same poll. The outer select has
            // no opportunity to poll its cancellation branch before this write.
            tokio::select! {
                biased;
                _ = &mut revoke => panic!("acknowledged a running handler"),
                _ = std::future::ready(()) => (),
            }
            assert_eq!(
                stream.write_u8(2).await.unwrap_err().kind(),
                ErrorKind::PermissionDenied
            );
            Ok(())
        })
        .await;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    revoke.await.unwrap();
    let mut bytes = Vec::new();
    peer.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, [1]);
}

#[tokio::test(start_paused = true)]
async fn ready_handshake_at_deadline_cannot_dispatch() {
    let r = registry(1);
    let (send, ready) = oneshot::channel();
    let mut attempt =
        Box::pin(r.serve(PHONE, "selah", Fixture::Delayed(ready), unreachable_handler));
    tokio::select! {
        biased;
        _ = &mut attempt => panic!("handshake unexpectedly completed"),
        _ = std::future::ready(()) => (),
    }
    tokio::time::advance(std::time::Duration::from_secs(10)).await;
    send.send(duplex(1).0).unwrap();
    assert_eq!(attempt.await.unwrap_err().kind(), ErrorKind::TimedOut);
}

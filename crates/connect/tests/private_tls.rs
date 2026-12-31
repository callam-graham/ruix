#![cfg(feature = "private-tls")]

use ruix_connect::adapter::{Adapter, Enrollment, Outcome};
use ruix_connect::{Client, Credential, Installation, Registry, private_tls};
use std::io;

// Inspect the negotiated test transport before handing ownership to the registry.
struct Inspect<'a>(private_tls::PrivateTls, &'a mut Option<Vec<u8>>);
impl Adapter for Inspect<'_> {
    type Stream = <private_tls::PrivateTls as Adapter>::Stream;
    fn admit(&mut self, e: Enrollment<'_>) -> io::Result<bool> {
        self.0.admit(e)
    }
    async fn establish(self, e: Enrollment<'_>) -> io::Result<Outcome<Self::Stream>> {
        let result = self.0.establish(e).await?;
        if let Outcome::ExternalPskWithFreshX25519MlKem768(stream) = &result {
            assert_eq!(stream.ssl().version_str(), "TLSv1.3");
            assert_eq!(
                stream.ssl().current_cipher().unwrap().name(),
                "TLS_CHACHA20_POLY1305_SHA256"
            );
            let previous = self.1;
            let share = stream.ssl().peer_tmp_key()?.raw_public_key()?;
            // The client key share contains a 1184-byte ML-KEM encapsulation
            // key followed by a 32-byte X25519 public key.
            assert_eq!(share.len(), 1216);
            if let Some(old) = previous.replace(share.clone()) {
                assert_ne!(old[..1184], share[..1184]);
                assert_ne!(old[1184..], share[1184..]);
            }
        }
        Ok(result)
    }
}
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PHONE: Installation = Installation([1; 16]);

fn credential(id: Installation, service: &str, key: u8) -> Credential {
    Credential::new([2; 16], 1, id, service.into(), [key; 32]).unwrap()
}

fn registry() -> Registry {
    let registry = Registry::ephemeral([2; 16], 1.try_into().unwrap());
    registry
        .grant(credential(PHONE, "selah", 42), "alice".into())
        .unwrap();
    registry
}

#[tokio::test]
async fn encrypted_round_trip() {
    let registry = registry();
    let client = Client::new(credential(PHONE, "selah", 42));
    let mut previous: Option<Vec<u8>> = None;
    for _ in 0..2 {
        let (outbound, inbound) = private_tls::pair();
        let (request, response) = tokio::join!(
            async {
                let mut stream = client.connect(outbound).await?;
                stream.write_u8(21).await?;
                stream.read_u8().await
            },
            registry.serve(
                PHONE,
                "selah",
                Inspect(inbound, &mut previous),
                async |identity, stream| {
                    assert_eq!(identity.user, "alice");
                    let value = stream.read_u8().await?;
                    stream.write_u8(value * 2).await
                }
            )
        );
        assert_eq!(request.unwrap(), 42);
        response.unwrap();
    }
}

#[tokio::test]
async fn mismatched_enrollments_never_reach_handler() {
    let registry = registry();
    for wrong in [
        credential(PHONE, "selah", 43),
        credential(PHONE, "imago", 42),
        credential(Installation([2; 16]), "selah", 42),
        Credential::new([3; 16], 1, PHONE, "selah".into(), [42; 32]).unwrap(),
        Credential::new([2; 16], 2, PHONE, "selah".into(), [42; 32]).unwrap(),
    ] {
        let client = Client::new(wrong);
        let (outbound, inbound) = private_tls::pair();
        let (request, response) = tokio::join!(
            client.connect(outbound),
            registry.serve(PHONE, "selah", inbound, async |_, _| panic!(
                "accepted invalid grant"
            ))
        );
        assert!(request.is_err());
        assert_eq!(
            response.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}

#[tokio::test]
async fn reenrollment_does_not_revive_an_encrypted_stream() {
    const NEW: Installation = Installation([4; 16]);
    let replacement = || Credential::new([2; 16], 2, NEW, "selah".into(), [43; 32]).unwrap();
    let registry = registry();
    let client = Client::new(credential(PHONE, "selah", 42));
    let (outbound, inbound) = private_tls::pair();
    let (request, response) = tokio::join!(
        async {
            let mut stream = client.connect(outbound).await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), 1);
            registry.rotate(PHONE, replacement()).await.unwrap();
            stream.read_u8().await
        },
        registry.serve(PHONE, "selah", inbound, async |identity, stream| {
            assert_eq!(identity.user, "alice");
            stream.write_u8(1).await?;
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            panic!("revoked handler still running")
        })
    );
    assert!(request.is_err());
    assert_eq!(
        response.unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );

    let (outbound, inbound) = private_tls::pair();
    let (old_client, server) = tokio::join!(
        client.connect(outbound),
        registry.serve(NEW, "selah", inbound, async |_, _| panic!(
            "accepted stale key"
        ))
    );
    assert!(old_client.is_err());
    assert_eq!(server.unwrap_err().kind(), io::ErrorKind::PermissionDenied);

    let replacement = Client::new(replacement());
    let (outbound, inbound) = private_tls::pair();
    let (new_client, server) = tokio::join!(
        replacement.connect(outbound),
        registry.serve(NEW, "selah", inbound, async |identity, _| {
            assert_eq!(identity.user, "alice");
            Ok(())
        })
    );
    new_client.unwrap();
    server.unwrap();
}

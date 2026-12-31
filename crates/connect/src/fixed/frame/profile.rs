// In-memory integration fixture. Both directions start with a reserved session.
use super::*;
use crate::{Credential, Installation, adapter, fixed::*, private_tls};

use std::{
    future::Future,
    io,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use zeroize::Zeroizing;

const ID: Installation = Installation([1; 16]);
include!("../schedule.rs");
impl Scope {
    fn derive(&self, root: &[u8; 32], purpose: u8) -> Zeroizing<[u8; 32]> {
        let mut out = Zeroizing::new([0; 32]);
        self.derive_into(root, ID.0, purpose, &mut out);
        out
    }
    fn credentials(&self, root: &[u8; 32]) -> Credential {
        Credential::new(
            self.server,
            self.epoch,
            ID,
            self.service.into(),
            *self.derive(root, 3),
        )
        .unwrap()
    }
    fn direction(&self, server: bool) -> Direction {
        let make = || {
            Channel::new(
                &self.derive(&[7; 32], if server { 2 } else { 1 }),
                server,
                ID.0,
                self.epoch,
                self.session,
            )
        };
        Direction {
            tx: Sender {
                channel: make(),
                last: 0,
            },
            rx: Receiver {
                channel: make(),
                high: 0,
                slots: [0; 64],
            },
        }
    }
}

struct Direction {
    tx: Sender,
    rx: Receiver,
}
#[derive(PartialEq, Clone, Copy)]
enum Fault {
    None,
    BadTag,
    WrongPsk,
    BadFinish,
    Revoke,
    WrongAck,
    BadRecord,
}
impl Direction {
    // Hand off bytes in order, simulating a reliable carrier in memory.
    async fn relay(
        &mut self,
        from: &mut DuplexStream,
        to: &mut DuplexStream,
        fault: Fault,
    ) -> io::Result<()> {
        let mut bytes = [0; 32768];
        let n = from.read(&mut bytes).await?;
        assert!(n > 0);
        if matches!(fault, Fault::BadFinish | Fault::BadRecord) {
            bytes[n - 1] ^= 1;
        }
        for piece in bytes[..n].chunks(1126) {
            let mut frame = self.tx.seal(piece).unwrap();
            if fault == Fault::BadTag {
                frame[HEADER] ^= 1;
            }
            let clear = self
                .rx
                .open(&frame, fault != Fault::Revoke)
                .ok_or(io::ErrorKind::PermissionDenied)?;
            assert!(self.rx.open(&frame, true).is_none());
            to.write_all(clear).await?;
        }
        Ok(())
    }
}

// Advance only the indicated peer. A pending handshake must have emitted its
// next flight into the in-memory pipe. The outer test bounds the whole exchange.
fn advance<F: Future>(f: Pin<&mut F>) -> Poll<F::Output> {
    f.poll(&mut Context::from_waker(Waker::noop()))
}
fn reject() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

async fn exchange(fault: Fault) -> io::Result<()> {
    let scope = Scope {
        server: [2; 16],
        service: "selah",
        epoch: 1,
        session: 9,
    };
    let mut up = scope.direction(false);
    let mut down = scope.direction(true);
    let client_key = scope.credentials(&[7; 32]);
    let server_key = scope.credentials(&[if fault == Fault::WrongPsk { 8 } else { 7 }; 32]);
    let (client, mut a) = private_tls::isolated(false);
    let mut client_open = std::pin::pin!(adapter::open(client, &client_key));
    assert!(advance(client_open.as_mut()).is_pending());
    let mut c = Handshake::admitted(true);
    let mut s = Handshake::admitted(false);
    let result = async {
        // No server handshake poll before the authenticated opening.
        let (server, mut b) = private_tls::isolated(true);
        up.relay(
            &mut a,
            &mut b,
            if fault == Fault::BadTag {
                fault
            } else {
                Fault::None
            },
        )
        .await?;
        assert!(up.tx.last >= 2);
        c.complete(true, ClientShare, true, true);
        let mut server_open = std::pin::pin!(adapter::open(server, &server_key));
        if advance(server_open.as_mut()).is_ready() {
            return Err(reject());
        }
        s.complete(false, ClientShare, true, true);
        down.relay(&mut b, &mut a, Fault::None).await?;
        s.complete(true, ServerShare, true, true);
        let Poll::Ready(client_result) = advance(client_open.as_mut()) else {
            return Err(reject());
        };
        let mut client = client_result?;
        c.complete(false, ServerShare, true, true);
        up.relay(
            &mut a,
            &mut b,
            if matches!(fault, Fault::BadFinish | Fault::Revoke) {
                fault
            } else {
                Fault::None
            },
        )
        .await?;
        c.complete(true, ClientFinish, true, true);
        let Poll::Ready(server_result) = advance(server_open.as_mut()) else {
            return Err(reject());
        };
        let mut server = server_result?;
        s.complete(false, ClientFinish, true, true);
        assert!(!permits(c.state, true, 1) && !permits(s.state, true, 1));
        let mut ack = ACK.to_vec();
        if fault == Fault::WrongAck {
            ack[0] ^= 1;
        }
        server.write_all(&ack).await?;
        down.relay(&mut b, &mut a, Fault::None).await?;
        s.complete(true, ServerFinish, true, true);
        let mut got = [0; ACK.len()];
        client.read_exact(&mut got).await?;
        c.complete(false, ServerFinish, true, got == ACK);
        if !c.record(true, 16384) {
            return Err(reject());
        }
        let data = [5; 16384];
        client.write_all(&data).await?;
        up.relay(
            &mut a,
            &mut b,
            if fault == Fault::BadRecord {
                fault
            } else {
                Fault::None
            },
        )
        .await?;
        let mut request = [0; 16384];
        server.read_exact(&mut request).await?;
        assert!(s.record(true, request.len()));
        assert_eq!(request, data);
        assert!(s.record(true, 2));
        server.write_all(b"ok").await?;
        down.relay(&mut b, &mut a, Fault::None).await?;
        let mut reply = [0; 2];
        client.read_exact(&mut reply).await?;
        assert!(c.record(true, reply.len()));
        assert_eq!(&reply, b"ok");
        Ok(())
    }
    .await;
    if result.is_err() {
        c.abort();
        s.abort();
        assert!(!c.record(true, 1) && !s.record(true, 1));
    }
    result
}

#[tokio::test]
async fn authenticated_hybrid_round_trip() {
    use tokio::time::{Duration, timeout};
    for fault in [
        Fault::None,
        Fault::BadTag,
        Fault::WrongPsk,
        Fault::BadFinish,
        Fault::Revoke,
        Fault::WrongAck,
        Fault::BadRecord,
    ] {
        let result = timeout(Duration::from_secs(2), exchange(fault))
            .await
            .unwrap();
        assert_eq!(result.is_ok(), fault == Fault::None);
    }
}

// Independent Python hmac.digest extract and one-block expand, SHA-256.
#[test]
fn key_schedule_vectors() {
    let scope = Scope {
        server: [2; 16],
        service: "selah",
        epoch: 1,
        session: 9,
    };
    let root = [7; 32];
    let expected = [
        [
            12, 28, 182, 63, 98, 90, 46, 160, 240, 249, 84, 31, 74, 35, 195, 152, 255, 103, 217,
            224, 47, 251, 114, 115, 160, 199, 105, 125, 199, 184, 102, 4,
        ],
        [
            238, 131, 224, 89, 37, 163, 92, 87, 143, 0, 32, 139, 126, 254, 24, 119, 121, 191, 231,
            183, 21, 186, 234, 149, 229, 19, 85, 135, 111, 200, 151, 220,
        ],
        [
            98, 38, 128, 95, 46, 238, 9, 36, 104, 48, 58, 186, 122, 30, 70, 39, 8, 149, 237, 73,
            74, 128, 30, 93, 34, 43, 61, 225, 164, 109, 98, 233,
        ],
    ];
    for purpose in 1..=3 {
        let key = scope.derive(&root, purpose);
        assert_eq!(*key, expected[purpose as usize - 1]);
        for other in [
            Scope { epoch: 2, ..scope },
            Scope {
                session: 10,
                ..scope
            },
            Scope {
                service: "imago",
                ..scope
            },
            Scope {
                server: [3; 16],
                ..scope
            },
        ] {
            assert_ne!(*key, *other.derive(&root, purpose));
        }
    }
}

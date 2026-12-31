// One synchronous loopback hop at a time. No retries, loss recovery or public sockets.
use super::*;
use std::{net::UdpSocket, time::Duration};

const HEADER: usize = 16 + 8 + 32;
const MAX: usize = HEADER + 4096;

fn transfer(src: &UdpSocket, dst: &UdpSocket, packet: &[u8], buf: &mut [u8]) -> usize {
    assert_eq!(src.send(packet).unwrap(), packet.len());
    dst.recv(buf).unwrap()
}

fn decode(packet: &[u8]) -> Option<(Installation, Frame)> {
    if !(HEADER + 1..=MAX).contains(&packet.len()) {
        return None;
    }
    let id = Installation(packet[..16].try_into().ok()?);
    let counter = u64::from_be_bytes(packet[16..24].try_into().ok()?);
    let tag = packet[24..HEADER].try_into().ok()?;
    Some((
        id,
        Frame {
            counter,
            tag,
            record: packet[HEADER..].to_vec(),
        },
    ))
}

struct Hop<'a> {
    gate: &'a Gate,
    frame: Frame,
    front: &'a mut DuplexStream,
    client: &'a UdpSocket,
    server: &'a UdpSocket,
}

// These byte copies deliberately rely on ordered, lossless local delivery.
// The experiment ends when the server verifies the client's Finished.
async fn pump(
    mut read: impl tokio::io::AsyncRead + Unpin,
    mut write: impl tokio::io::AsyncWrite + Unpin,
    src: &UdpSocket,
    dst: &UdpSocket,
) -> io::Result<()> {
    let mut chunk = [0; 4096];
    let mut packet = [0; 4096];
    loop {
        let n = read.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        let got = transfer(src, dst, &chunk[..n], &mut packet);
        write.write_all(&packet[..got]).await?;
    }
}

impl Adapter for Hop<'_> {
    type Stream = SslStream<DuplexStream>;
    fn admit(&mut self, grant: Enrollment<'_>) -> io::Result<bool> {
        self.gate
            .admit(grant.installation(), grant.service(), &self.frame)
    }

    async fn establish(self, grant: Enrollment<'_>) -> io::Result<Outcome<Self::Stream>> {
        let (mut back, server) = pair();
        back.io.write_all(&self.frame.record).await?;
        let (fr, fw) = tokio::io::split(self.front);
        let (br, bw) = tokio::io::split(back.io);
        tokio::select! {
            result = server.establish(grant) => result,
            _ = pump(fr, bw, self.client, self.server) => Ok(Outcome::Rejected),
            _ = pump(br, fw, self.server, self.client) => Ok(Outcome::Rejected),
        }
    }
}

#[tokio::test]
#[ignore = "run through docs/application-transport/lab/udp.py in a fresh network namespace"]
async fn isolated_udp() {
    let host = match std::env::var("RUIX_LAB_IP").unwrap().as_str() {
        "4" => "127.0.0.1",
        "6" => "::1",
        _ => panic!("unknown family"),
    };
    let case = std::env::var("RUIX_LAB_CASE").unwrap();
    let client = UdpSocket::bind((host, 41001)).unwrap();
    let server = UdpSocket::bind((host, 41002)).unwrap();
    for (src, dst) in [(&client, &server), (&server, &client)] {
        src.connect(dst.local_addr().unwrap()).unwrap();
        src.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    }
    let registry = Registry::ephemeral([2; 16], 1.try_into().unwrap());
    registry.grant(credential(), "alice".into()).unwrap();
    let gate = Gate::new(OUTER);
    let (outbound, front) = pair();
    let app = Client::new(credential());
    let (connected, served) = tokio::join!(app.connect(outbound), async {
        let mut front = front.io;
        let mut header = [0; 5];
        front.read_exact(&mut header).await.unwrap();
        let mut record = header.to_vec();
        record.resize(5 + u16::from_be_bytes([header[3], header[4]]) as usize, 0);
        front.read_exact(&mut record[5..]).await.unwrap();
        let first = frame(1, record);
        let mut packet = [
            ID.0.as_slice(),
            &first.counter.to_be_bytes(),
            &first.tag,
            &first.record,
        ]
        .concat();
        match case.as_str() {
            "valid" => (),
            "empty" => packet.clear(),
            "short" => packet.truncate(HEADER - 1),
            "oversize" => packet.resize(MAX + 20, 0),
            "unknown" => packet[0] ^= 1,
            "bad-tag" => packet[24] ^= 1,
            "altered" => packet[HEADER] ^= 1,
            "replay" => assert!(gate.admit(ID, SERVICE, &first).unwrap()),
            "revoked" => registry.revoke(ID).await.unwrap(),
            _ => panic!("unknown case"),
        }
        // One extra byte detects UDP truncation before parsing.
        let mut buf = [0; MAX + 1];
        let n = transfer(&client, &server, &packet, &mut buf);
        let Some((id, frame)) = decode(&buf[..n]) else {
            return false;
        };
        let hop = Hop {
            gate: &gate,
            frame,
            front: &mut front,
            client: &client,
            server: &server,
        };
        registry
            .serve(id, SERVICE, hop, async |identity, _| {
                assert_eq!(identity.user, "alice");
                Ok(())
            })
            .await
            .is_ok()
    });
    assert_eq!(served, case == "valid");
    assert_eq!(connected.is_ok(), served);
    assert_eq!(
        *gate.last.lock().unwrap(),
        u64::from(served || case == "replay")
    );
}

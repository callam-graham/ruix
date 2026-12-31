// Private controls only. No grant protocol. Same TLS provider and payloads.
use quinn::{
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
    Endpoint,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{
    rustls::{self, pki_types::PrivatePkcs8KeyDer},
    TlsAcceptor, TlsConnector,
};

const LARGE: usize = 256 * 1024;
async fn serve(mut rx: impl AsyncRead + Unpin, mut tx: impl AsyncWrite + Unpin) {
    for size in [1024, LARGE] {
        assert_eq!(rx.read_u8().await.unwrap(), 1);
        tx.write_all(&vec![42; size]).await.unwrap();
        tx.flush().await.unwrap();
    }
    assert_eq!(rx.read_u8().await.unwrap(), 2);
}

async fn measure(
    mut rx: impl AsyncRead + Unpin,
    mut tx: impl AsyncWrite + Unpin,
    start: Instant,
) -> (u128, u128) {
    let mut elapsed = [0; 2];
    for (index, size) in [1024, LARGE].into_iter().enumerate() {
        let mut data = vec![0; size];
        let then = if index == 0 { start } else { Instant::now() };
        tx.write_u8(1).await.unwrap();
        tx.flush().await.unwrap();
        rx.read_exact(&mut data).await.unwrap();
        elapsed[index] = then.elapsed().as_micros();
        assert!(data.iter().all(|b| *b == 42));
    }
    tx.write_u8(2).await.unwrap();
    tx.flush().await.unwrap();
    (elapsed[0], elapsed[1])
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    let provider = Arc::new(provider);
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let mut client = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    client.resumption = rustls::client::Resumption::disabled();
    let mut server = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )
        .unwrap();
    server.send_tls13_tickets = 0;
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let connector = TlsConnector::from(Arc::new(client.clone()));
    let acceptor = TlsAcceptor::from(Arc::new(server.clone()));
    let qs = Endpoint::server(
        quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(server).unwrap())),
        "127.0.0.1:0".parse().unwrap(),
    )
    .unwrap();
    let mut qc = Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    qc.set_default_client_config(quinn::ClientConfig::new(Arc::new(
        QuicClientConfig::try_from(client).unwrap(),
    )));
    println!("sample,protocol,cold_us,warm_us");
    for i in 0..30 {
        for use_quic in [i % 2 == 0, i % 2 != 0] {
            let trial = async {
                let start = Instant::now();
                if use_quic {
                    let a = async {
                        let conn = qs.accept().await.unwrap().await.unwrap();
                        let (tx, rx) = conn.accept_bi().await.unwrap();
                        serve(rx, tx).await;
                        conn.close(0u32.into(), b"done");
                    };
                    let b = async {
                        let conn = qc
                            .connect(qs.local_addr().unwrap(), "localhost")
                            .unwrap()
                            .await
                            .unwrap();
                        let (tx, rx) = conn.open_bi().await.unwrap();
                        let result = measure(rx, tx, start).await;
                        conn.closed().await;
                        result
                    };
                    tokio::join!(a, b).1
                } else {
                    let a = async {
                        let (sock, _) = tcp.accept().await.unwrap();
                        sock.set_nodelay(true).unwrap();
                        let (rx, tx) = tokio::io::split(acceptor.accept(sock).await.unwrap());
                        serve(rx, tx).await;
                    };
                    let b = async {
                        let sock = TcpStream::connect(tcp.local_addr().unwrap()).await.unwrap();
                        sock.set_nodelay(true).unwrap();
                        let (rx, tx) = tokio::io::split(
                            connector
                                .connect("localhost".try_into().unwrap(), sock)
                                .await
                                .unwrap(),
                        );
                        measure(rx, tx, start).await
                    };
                    tokio::join!(a, b).1
                }
            };
            let (cold, warm) = tokio::time::timeout(Duration::from_secs(20), trial)
                .await
                .unwrap();
            println!(
                "{i},{},{cold},{warm}",
                if use_quic { "quic" } else { "tcp" }
            );
        }
    }
}

// Private performance control only. One writer and reader alternate in batches.
use super::*;
use std::io::Read;
use std::net::{TcpListener, TcpStream};

struct Pair([TcpStream; 2]);
impl Pair {
    fn new() -> Self {
        let (client, server) = if std::env::var_os("WG_PAIR").is_some() {
            use std::os::fd::AsFd;
            let client = TcpStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
            let server = TcpStream::from(io::stdout().as_fd().try_clone_to_owned().unwrap());
            assert_eq!(client.peer_addr().unwrap(), server.local_addr().unwrap());
            assert_eq!(server.peer_addr().unwrap(), client.local_addr().unwrap());
            (client, server)
        } else {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client =
                TcpStream::connect_timeout(&listener.local_addr().unwrap(), Duration::from_secs(5))
                    .unwrap();
            let (server, peer) = listener.accept().unwrap();
            assert_eq!(peer, client.local_addr().unwrap());
            (client, server)
        };
        for socket in [&client, &server] {
            socket.set_nodelay(true).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(10)))
                .unwrap();
        }
        Self([client, server])
    }
}
impl Transfer for Pair {
    fn transfer(&mut self, from: usize, data: &[u8]) -> Vec<u8> {
        self.0[from].write_all(data).unwrap();
        let mut buf = vec![0; data.len()];
        self.0[1 - from].read_exact(&mut buf).unwrap();
        buf
    }
}
pub fn run(depth: usize, records: usize) {
    let mut pair = Pair::new();
    let mut session = noise::Session::new(&mut pair);
    session.send(&mut pair, 0, b"confirm");
    let start = Instant::now();
    let mut stats = Playback::new(start);
    // Fixed-size ciphertexts. The harness knows every length in advance.
    let mut buf = [0; 16384 + 16];
    for i in 0..records {
        let end = if i == 0 { depth } else { i + depth };
        let begin = if i == 0 { 0 } else { end - 1 };
        for j in begin..end.min(records) {
            let data = session.encode(&[j as u8; 16384]);
            assert_eq!(data.len(), buf.len());
            pair.0[1].write_all(&data).unwrap();
        }
        pair.0[0].read_exact(&mut buf).unwrap();
        session.verify(&buf, &[i as u8; 16384]);
        stats.record();
    }
    let result = format!(
        "{} {:.3} - - {}",
        records,
        records as f64 / 64. / start.elapsed().as_secs_f64(),
        stats
    );
    if std::env::var_os("WG_PAIR").is_some() {
        eprintln!("{result}");
    } else {
        println!("{result}");
    }
}

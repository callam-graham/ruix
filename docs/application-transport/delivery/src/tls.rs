use super::*;
use openssl::ssl::{
    ErrorCode, Ssl, SslContextBuilder, SslMethod, SslOptions, SslSessionCacheMode, SslStream,
    SslVerifyMode, SslVersion,
};
use std::{collections::VecDeque, io::Read};

#[derive(Default)]
struct Pipe {
    feed: VecDeque<u8>,
    flight: Vec<u8>,
}
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.feed.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.feed.read(buf)
    }
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.flight.extend(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn endpoint(server: bool, psk: [u8; 32]) -> SslStream<Pipe> {
    let mut ctx = SslContextBuilder::new(SslMethod::tls()).unwrap();
    ctx.set_min_proto_version(Some(SslVersion::TLS1_3)).unwrap();
    ctx.set_max_proto_version(Some(SslVersion::TLS1_3)).unwrap();
    ctx.set_groups_list("X25519MLKEM768").unwrap();
    ctx.set_ciphersuites("TLS_CHACHA20_POLY1305_SHA256")
        .unwrap();
    ctx.clear_options(SslOptions::from_bits_retain(1 << 10));
    ctx.set_session_cache_mode(SslSessionCacheMode::OFF);
    ctx.set_num_tickets(0).unwrap();
    ctx.set_max_early_data(0).unwrap();
    let id = b"ruix-connect-v1/01010101010101010101010101010101/selah";
    if server {
        ctx.set_psk_server_callback(move |_, offered, key| {
            if offered != Some(id) {
                return Ok(0);
            }
            key[..32].copy_from_slice(&psk);
            Ok(32)
        });
    } else {
        ctx.set_verify(SslVerifyMode::PEER);
        ctx.set_psk_client_callback(move |_, _, name, key| {
            name[..id.len()].copy_from_slice(id);
            name[id.len()] = 0;
            key[..32].copy_from_slice(&psk);
            Ok(32)
        });
    }
    let mut ssl = Ssl::new(&ctx.build()).unwrap();
    if server {
        ssl.set_accept_state()
    } else {
        ssl.set_connect_state()
    }
    SslStream::new(ssl, Pipe::default()).unwrap()
}
pub struct Session([SslStream<Pipe>; 2]);
impl Session {
    fn relay(&mut self, l: &mut impl Transfer, i: usize) {
        let data = std::mem::take(&mut self.0[i].get_mut().flight);
        if !data.is_empty() {
            self.0[1 - i].get_mut().feed.extend(l.transfer(i, &data));
        }
    }
    pub fn new(l: &mut impl Transfer) -> Self {
        let mut s = Self([endpoint(false, [7; 32]), endpoint(true, [7; 32])]);
        for i in [0, 1, 0, 1] {
            if let Err(e) = s.0[i].do_handshake() {
                assert_eq!(e.code(), ErrorCode::WANT_READ);
            }
            s.relay(l, i);
        }
        s.check();
        s
    }
    #[cfg(feature = "smoltcp")]
    pub fn hybrid(l: &mut impl Transfer) -> Self {
        let mut s = Self([
            endpoint(false, hybrid::key(3)),
            endpoint(true, hybrid::key(3)),
        ]);
        let mut controller = hybrid::Controller::default();
        for (event, i) in [0, 1, 0, 1].into_iter().enumerate() {
            let result = s.0[i].do_handshake();
            if event < 2 {
                assert_eq!(result.unwrap_err().code(), ErrorCode::WANT_READ);
            } else {
                result.unwrap();
            }
            if event > 0 {
                controller.flight(event as u8, 1 - i);
            }
            if event < 3 {
                assert!(!s.0[i].get_ref().flight.is_empty());
            }
            s.relay(l, i);
        }
        s.check();
        s.send(l, 1, hybrid::Controller::ack());
        controller.flight(4, 1);
        controller.confirmed();
        s
    }
    fn check(&self) {
        for stream in &self.0 {
            let ssl = stream.ssl();
            assert!(
                ssl.is_init_finished() && ssl.session_reused() && ssl.peer_certificate().is_none()
            );
        }
        assert_eq!(
            self.0[1]
                .ssl()
                .peer_tmp_key()
                .unwrap()
                .raw_public_key()
                .unwrap()
                .len(),
            1216
        );
    }
    pub fn send(&mut self, l: &mut impl Transfer, i: usize, data: &[u8]) {
        self.0[i].write_all(data).unwrap();
        self.relay(l, i);
        let mut got = vec![0; data.len()];
        self.0[1 - i].read_exact(&mut got).unwrap();
        assert_eq!(got, data);
    }

    pub fn encode(&mut self, data: &[u8]) -> Vec<u8> {
        self.0[1].write_all(data).unwrap();
        std::mem::take(&mut self.0[1].get_mut().flight)
    }
    pub fn verify(&mut self, record: &[u8], expected: &[u8]) {
        self.0[0].get_mut().feed.extend(record);
        let mut got = vec![0; expected.len()];
        self.0[0].read_exact(&mut got).unwrap();
        assert_eq!(got, expected);
    }
}

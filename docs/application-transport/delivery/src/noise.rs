use super::*;
use clatter::{
    HybridHandshake, HybridHandshakeParams,
    crypto::{cipher::ChaChaPoly, dh::X25519, hash::Sha512, kem::rust_crypto_ml_kem::MlKem768},
    handshakepattern::noise_hybrid_nn_psk0,
    traits::Handshaker,
};
pub struct Session([clatter::transportstate::TransportState<ChaChaPoly, Sha512>; 2]);
impl Session {
    pub fn new(l: &mut impl Transfer) -> Self {
        let new = |initiator| {
            let mut h = HybridHandshake::<X25519, MlKem768, MlKem768, ChaChaPoly, Sha512>::new(
                HybridHandshakeParams::new(noise_hybrid_nn_psk0(), initiator),
            )
            .unwrap();
            h.push_psk(&[7; 32]);
            h
        };
        let mut a = new(true);
        let mut b = new(false);
        let mut buf = [0; 4096];
        let mut dst = [0; 4096];
        let n = a.write_message(&[], &mut buf).unwrap();
        b.read_message(&l.transfer(0, &buf[..n]), &mut dst).unwrap();
        let n = b.write_message(&[], &mut buf).unwrap();
        a.read_message(&l.transfer(1, &buf[..n]), &mut dst).unwrap();
        Self([a.finalize().unwrap(), b.finalize().unwrap()])
    }
    pub fn send(&mut self, l: &mut impl Transfer, i: usize, data: &[u8]) {
        let mut buf = vec![0; data.len() + 16];
        let n = self.0[i].send(data, &mut buf).unwrap();
        let mut out = vec![0; data.len()];
        let m = self.0[1 - i]
            .receive(&l.transfer(i, &buf[..n]), &mut out)
            .unwrap();
        assert_eq!(&out[..m], data);
    }

    pub fn encode(&mut self, data: &[u8]) -> Vec<u8> {
        let mut buf = vec![0; data.len() + 16];
        let n = self.0[1].send(data, &mut buf).unwrap();
        buf.truncate(n);
        buf
    }
    pub fn verify(&mut self, record: &[u8], expected: &[u8]) {
        let mut got = vec![0; expected.len()];
        let n = self.0[0].receive(record, &mut got).unwrap();
        assert_eq!(&got[..n], expected);
    }
}

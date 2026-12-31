// One complete in-memory record per operation. None means authenticated close.
use super::{Message, Result, Session, Traffic, Zeroizing, wire};
use chacha20poly1305::{AeadInPlace, ChaCha20Poly1305, KeyInit, Nonce};

pub(super) struct Channel {
    state: Session,
    client: bool,
    hash: [u8; 32],
    pub(super) keys: Option<Traffic>,
}

impl Channel {
    pub(super) fn new(state: Session, client: bool, hash: [u8; 32], keys: Traffic) -> Self {
        Self {
            state,
            client,
            hash,
            keys: Some(keys),
        }
    }

    fn parameters(
        &self,
        keys: &Traffic,
        send: bool,
        seq: u64,
        close: bool,
        len: usize,
    ) -> (ChaCha20Poly1305, Nonce, [u8; 44]) {
        let from_client = self.client == send;
        let (key, iv) = if from_client {
            (&keys.client, &keys.client_iv)
        } else {
            (&keys.server, &keys.server_iv)
        };
        let mut nonce = **iv;
        for (b, c) in nonce[4..].iter_mut().zip(seq.to_be_bytes()) {
            *b ^= c;
        }
        let mut aad = [0; 44];
        aad[..32].copy_from_slice(&self.hash);
        aad[32] = u8::from(!from_client);
        aad[33] = if close { 6 } else { 5 };
        aad[34..36].copy_from_slice(&(len as u16).to_be_bytes());
        aad[36..].copy_from_slice(&seq.to_be_bytes());
        (ChaCha20Poly1305::new((&**key).into()), nonce.into(), aad)
    }

    // The keys are taken before any provider call. Only a successful,
    // nonterminal operation may restore them.
    pub(super) fn seal(&mut self, now: u64, current: bool, data: Option<&[u8]>) -> Result<Vec<u8>> {
        let keys = self.keys.take().ok_or(())?;
        let close = data.is_none();
        let plain = data.unwrap_or_default();
        let seq = self
            .state
            .preview_send(now, current, plain.len() as u64, close)
            .ok_or(())?;
        let (cipher, nonce, aad) = self.parameters(&keys, true, seq, close, plain.len());
        let mut body = Zeroizing::new(plain.to_vec());
        let tag = cipher
            .encrypt_in_place_detached(&nonce, &aad, &mut body)
            .map_err(|_| ())?;
        let msg = Message::Record {
            seq,
            close,
            ciphertext: &body,
            tag: tag.into(),
        };
        let mut out = Vec::with_capacity(27 + body.len());
        let sent = wire::send(&mut self.state, now, current, &msg, &mut out);
        let (ok, retain, _) =
            self.state
                .settle_record(now, true, sent, out.len() == 27 + body.len(), true, close);
        if !ok {
            return Err(());
        }
        if retain {
            self.keys = Some(keys);
        }
        Ok(out)
    }

    pub(super) fn open(
        &mut self,
        now: u64,
        current: bool,
        mut input: &[u8],
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let keys = self.keys.take().ok_or(())?;
        let mut authenticated = false;
        let mut result = None;
        let mut state = self.state;
        let accepted = wire::receive(
            &mut state,
            now,
            current,
            &mut input,
            &mut [0; 16384],
            |msg| {
                let Message::Record {
                    seq,
                    close,
                    ciphertext,
                    tag,
                } = msg
                else {
                    return false;
                };
                let (cipher, nonce, aad) =
                    self.parameters(&keys, false, *seq, *close, ciphertext.len());
                let mut buf = Zeroizing::new(ciphertext.to_vec());
                if cipher
                    .decrypt_in_place_detached(&nonce, &aad, &mut buf, tag.into())
                    .is_err()
                {
                    return false;
                }
                authenticated = true;
                if !close {
                    result = Some(buf);
                }
                true
            },
        );
        self.state = state;
        let (ok, retain, release) = self.state.settle_record(
            now,
            false,
            accepted,
            input.is_empty(),
            authenticated,
            result.is_none(),
        );
        if !ok {
            return Err(());
        }
        if retain {
            self.keys = Some(keys);
        }
        Ok(if release { result } else { None })
    }
}

use super::{Fault, exchange};
#[test]
fn bidirectional_data_and_half_close() {
    let (mut a, mut b) = exchange(Fault::None).unwrap();
    for seq in 0..3u64 {
        let data = [7; 16384];
        let record = a.seal(5, true, Some(&data)).unwrap();
        assert_eq!(&record[3..11], &seq.to_be_bytes());
        assert_eq!(b.open(5, true, &record).unwrap().unwrap().as_slice(), data);
    }
    let end = a.seal(6, true, None).unwrap();
    assert!(b.open(6, true, &end).unwrap().is_none());
    let reply = b.seal(7, true, Some(b"reply")).unwrap();
    assert_eq!(
        a.open(7, true, &reply).unwrap().unwrap().as_slice(),
        b"reply"
    );
    let end = b.seal(8, true, None).unwrap();
    assert!(a.open(8, true, &end).unwrap().is_none());
    for peer in [&mut a, &mut b] {
        assert!(peer.state.finished() && peer.keys.is_none());
        assert!(peer.seal(9, true, None).is_err());
    }
}
#[test]
fn failed_open_retires_keys() {
    for fault in 0..10 {
        let (mut a, mut b) = exchange(Fault::None).unwrap();
        let data = if fault == 8 {
            None
        } else {
            Some(b"x".as_slice())
        };
        let mut record = a.seal(5, true, data).unwrap();
        match fault {
            0 => record[10] ^= 1,
            1 => record[11] ^= 1,
            2 => record[12] ^= 1,
            3 => record.truncate(12),
            4 => record.push(0),
            5 => {
                b.open(5, true, &record).unwrap();
            }
            6 => b = a,
            7 => b.hash[0] ^= 1,
            8 => {
                record[11] ^= 1;
            }
            _ => {}
        }
        assert!(b.open(5, fault != 9, &record).is_err());
        assert!(b.keys.is_none());
        assert!(b.seal(6, true, None).is_err());
    }
}
#[test]
fn failed_seal_retires_keys() {
    for (current, data) in [(false, &[1][..]), (true, &[]), (true, &[1; 16385])] {
        let (mut a, _) = exchange(Fault::None).unwrap();
        assert!(a.seal(5, current, Some(data)).is_err());
        assert!(a.keys.is_none());
    }
    let (mut a, _) = exchange(Fault::None).unwrap();
    a.seal(5, true, None).unwrap();
    assert!(a.seal(6, true, Some(b"x")).is_err());
    assert!(a.keys.is_none());
}

// Independently consume the actual header and ciphertext, using the other
// peer's key material. This checks the layout even if seal and open agree
// on a mistaken direction byte or sequence encoding.
#[cfg(feature = "aws")]
#[test]
fn independent_record_reader() {
    use aws_lc_rs::aead;
    let (mut client, mut server) = exchange(Fault::None).unwrap();
    for direction in [0u8, 1] {
        let (sender, receiver) = if direction == 0 {
            (&mut client, &server)
        } else {
            (&mut server, &client)
        };
        let keys = receiver.keys.as_ref().unwrap();
        let (key, iv) = if direction == 0 {
            (&keys.client, &keys.client_iv)
        } else {
            (&keys.server, &keys.server_iv)
        };
        let reader = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &**key).unwrap(),
        );
        for seq in 0..=257u64 {
            let data = if seq == 257 {
                None
            } else {
                Some(b"example".as_slice())
            };
            let mut record = sender.seal(5, true, data).unwrap();
            let (header, body) = record.split_at_mut(11);
            assert_eq!(header[0], if data.is_some() { 5 } else { 6 });
            assert_eq!(
                &header[1..3],
                &(data.unwrap_or_default().len() as u16).to_be_bytes()
            );
            assert_eq!(&header[3..], &seq.to_be_bytes());
            let mut aad = receiver.hash.to_vec();
            aad.push(direction);
            aad.extend_from_slice(header);
            let mut nonce = **iv;
            let tail = u64::from_be_bytes(nonce[4..].try_into().unwrap()) ^ seq;
            nonce[4..].copy_from_slice(&tail.to_be_bytes());
            let plain = reader
                .open_in_place(
                    aead::Nonce::assume_unique_for_key(nonce),
                    aead::Aad::from(aad),
                    body,
                )
                .unwrap();
            assert_eq!(plain, data.unwrap_or_default());
        }
    }
}

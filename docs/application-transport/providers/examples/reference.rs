// Independent generator for public, deterministic test inputs only.
// No imports from the fixture, controller, framing or RustCrypto adapters.
use aws_lc_rs::{aead, agreement as dh, digest, hkdf, hmac};
use libcrux_ml_kem::mlkem768::portable;
use std::fmt::Write;

fn emit(label: &str, bytes: &[u8]) {
    let mut hex = String::new();
    for b in bytes {
        write!(hex, "{b:02x}").unwrap();
    }
    println!("{label} {hex}");
}
fn hash(data: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, data).as_ref().to_vec()
}
fn mac(key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data)
        .as_ref()
        .to_vec()
}
struct Size(usize);
impl hkdf::KeyType for Size {
    fn len(&self) -> usize {
        self.0
    }
}
fn derive(prk: &[u8], label: &str, context: &[u8], size: usize) -> Vec<u8> {
    let prk = hkdf::Prk::new_less_safe(hkdf::HKDF_SHA256, prk);
    let mut output = vec![0; size];
    prk.expand(
        &[
            &(label.len() as u16).to_be_bytes(),
            label.as_bytes(),
            context,
        ],
        Size(size),
    )
    .unwrap()
    .fill(&mut output)
    .unwrap();
    output
}
fn main() {
    let wire = std::env::args().nth(1).as_deref() == Some("wire1");
    let emit = |name: &str, bytes: &[u8]| {
        if !wire {
            emit(name, bytes)
        }
    };
    let v3 = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("draft1" | "wire1") => true,
        _ => panic!("unknown profile"),
    };
    let session = if v3 {
        vec![if wire { 9 } else { 8 }; 32]
    } else {
        1u64.to_be_bytes().to_vec()
    };
    let mut transcript = if v3 {
        b"\x00\x19ruix-connect/fixed/draft1\x03\x01".to_vec()
    } else {
        b"\x00\x19ruix-connect/fixed/draft0\x02\x01".to_vec()
    };
    transcript.extend([3; 16]);
    transcript.extend([4; 16]);
    transcript.extend(1u64.to_be_bytes());
    transcript.extend(&session);
    transcript.extend(b"\x00\x05selah");
    let h = hash(&transcript);
    let root = mac(&h, &[1; 32]);
    let psk = derive(&root, "handshake", &h, 32);
    emit("psk", &psk);
    let key = derive(&root, "client envelope", &h, 32);
    let mut numbers = [0u64; 2];
    let mut packet = |server: bool, bytes: &[u8]| {
        if !wire {
            return;
        }
        let i = usize::from(server);
        let label = if server {
            "server envelope"
        } else {
            "client envelope"
        };
        let outer = derive(&root, label, &h, 32);
        for part in bytes.chunks(1102) {
            numbers[i] += 1;
            let mut p = vec![3, i as u8];
            p.extend([4; 16]);
            p.extend(1u64.to_be_bytes());
            p.extend(&session);
            p.extend(numbers[i].to_be_bytes());
            p.extend(part);
            p.extend(mac(&outer, &p));
            crate::emit(
                &format!("{}_{}", if server { "s" } else { "c" }, numbers[i]),
                &p,
            );
        }
    };
    let pair = portable::generate_key_pair([2; 64]);
    let x = dh::PrivateKey::from_private_key(&dh::X25519, &[3; 32]).unwrap();
    let y = dh::PrivateKey::from_private_key(&dh::X25519, &[6; 32]).unwrap();
    let mut first = vec![1, 4, 224];
    first.extend([4; 32]);
    first.extend(pair.pk());
    first.extend(x.compute_public_key().unwrap().as_ref());
    emit("M1", &first);
    packet(false, &first);
    transcript.extend(&first);
    for (i, chunk) in first.chunks(if v3 { 1102 } else { 1126 }).enumerate() {
        let mut packet = vec![if v3 { 3 } else { 2 }, 0];
        packet.extend([4; 16]);
        packet.extend(1u64.to_be_bytes());
        packet.extend(&session);
        packet.extend((i as u64 + 1).to_be_bytes());
        packet.extend(chunk);
        packet.extend(mac(&key, &packet));
        emit(&format!("packet{}", i + 1), &packet);
    }
    let (ct, mut shared) = portable::encapsulate(pair.public_key(), [5; 32]);
    assert_eq!(portable::decapsulate(pair.private_key(), &ct), shared);
    let public = y.compute_public_key().unwrap();
    let mut second = vec![2, 4, 128];
    second.extend([7; 32]);
    second.extend(ct.as_slice());
    second.extend(public.as_ref());
    let peer = dh::UnparsedPublicKey::new(&dh::X25519, public.as_ref());
    let ikm = dh::agree(&x, peer, (), |dh_secret| {
        Ok([shared.as_slice(), dh_secret].concat())
    })
    .unwrap();
    shared.fill(0);
    let hs = mac(&psk, &ikm);
    emit("hs", &hs);
    emit("M2", &second);
    packet(true, &second);
    transcript.extend(second);
    for (kind, label) in [(3, "client finished"), (4, "server finished")] {
        let t = hash(&transcript);
        emit(if kind == 3 { "T2" } else { "T3" }, &t);
        let mut message = vec![kind, 0, 32];
        message.extend(mac(&derive(&hs, label, &t, 32), &t));
        emit(if kind == 3 { "M3" } else { "M4" }, &message);
        packet(kind == 4, &message);
        transcript.extend(message);
    }
    let t = hash(&transcript);
    emit("T4", &t);
    if wire {
        let record = |client: bool, seq: u64, text: &[u8]| {
            let name = if client { "client" } else { "server" };
            let key = derive(&hs, &format!("{name} traffic"), &t, 32);
            let mut iv = derive(&hs, &format!("{name} iv"), &t, 12);
            for (b, n) in iv[4..].iter_mut().zip(seq.to_be_bytes()) {
                *b ^= n;
            }
            let mut msg = vec![if text.is_empty() { 6 } else { 5 }];
            msg.extend((text.len() as u16).to_be_bytes());
            msg.extend(seq.to_be_bytes());
            let aad = [t.as_slice(), &[u8::from(!client)], &msg].concat();
            let cipher = aead::LessSafeKey::new(
                aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).unwrap(),
            );
            let mut data = text.to_vec();
            cipher
                .seal_in_place_append_tag(
                    aead::Nonce::assume_unique_for_key(iv.try_into().unwrap()),
                    aead::Aad::from(aad),
                    &mut data,
                )
                .unwrap();
            msg.extend(data);
            msg
        };
        let receipt = |control: &[u8]| [vec![4], hash(control)].concat();
        let request = [vec![3], record(true, 0, b"stream")].concat();
        packet(false, &request);
        packet(true, &receipt(&request));
        let data = record(false, 0, &[0; 16384]);
        for (i, part) in data.chunks(1093).enumerate() {
            let mut chunk = vec![1];
            chunk.extend((i as u64).to_be_bytes());
            chunk.extend(part);
            packet(true, &chunk);
            let mut ack = vec![2];
            ack.extend((i as u64 + 1).to_be_bytes());
            ack.extend([0; 8]);
            packet(false, &ack);
        }
        let cancel = [vec![5], record(true, 1, b"cancel")].concat();
        packet(false, &cancel);
        packet(true, &receipt(&cancel));
        let close = [vec![3], record(false, 1, &[])].concat();
        packet(true, &close);
        packet(false, &receipt(&close));
        let end = [vec![3], record(true, 2, &[])].concat();
        packet(false, &end);
        packet(true, &receipt(&end)); // lost before arrival
        packet(false, &end); // exact retry in a new envelope
        packet(true, &receipt(&end));
        return;
    }
    for (dir, name) in [(0, "client"), (1, "server")] {
        let key = derive(&hs, &format!("{name} traffic"), &t, 32);
        let iv = derive(&hs, &format!("{name} iv"), &t, 12);
        emit(&format!("{name}_key"), &key);
        emit(&format!("{name}_iv"), &iv);
        let cipher =
            aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).unwrap());
        for (seq, text) in [b"selah".as_slice(), b"second", b""]
            .into_iter()
            .enumerate()
        {
            let mut nonce: [u8; 12] = iv.as_slice().try_into().unwrap();
            nonce[11] ^= seq as u8;
            let mut header = vec![if text.is_empty() { 6 } else { 5 }, 0, text.len() as u8];
            header.extend((seq as u64).to_be_bytes());
            let aad = [t.as_slice(), &[dir], &header].concat();
            let mut body = text.to_vec();
            cipher
                .seal_in_place_append_tag(
                    aead::Nonce::assume_unique_for_key(nonce),
                    aead::Aad::from(aad),
                    &mut body,
                )
                .unwrap();
            header.extend(body);
            emit(&format!("{name}_{seq}"), &header);
        }
    }
}

// Standalone generated-key interoperability checks. No protocol or credentials.
#[cfg(feature = "aws")]
fn aws() {
    use aws_lc_rs::{aead, agreement as dh, hkdf, hmac, rand::SystemRandom};
    let generate = || dh::EphemeralPrivateKey::generate(&dh::X25519, &SystemRandom::new()).unwrap();
    let peer = dh::UnparsedPublicKey::new(&dh::X25519, generate().compute_public_key().unwrap());
    dh::agree_ephemeral(generate(), &peer, (), |key| {
        assert_eq!(key.len(), 32);
        Ok(())
    })
    .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, b"test");
    let tag = hmac::sign(&key, b"fixture");
    hmac::verify(&key, b"fixture", tag.as_ref()).unwrap();
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"salt").extract(b"fixture");
    let mut bytes = [0; 32];
    prk.expand(&[b"test"], hkdf::HKDF_SHA256)
        .unwrap()
        .fill(&mut bytes)
        .unwrap();
    std::hint::black_box(bytes);
    let cipher =
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &[1; 32]).unwrap());
    let mut data = b"fixture".to_vec();
    cipher
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key([0; 12]),
            aead::Aad::empty(),
            &mut data,
        )
        .unwrap();
    assert_eq!(
        cipher
            .open_in_place(
                aead::Nonce::assume_unique_for_key([0; 12]),
                aead::Aad::empty(),
                &mut data
            )
            .unwrap(),
        b"fixture"
    );
    use aws_lc_rs::kem::{DecapsulationKey, EncapsulationKey, ML_KEM_768};
    let sk = DecapsulationKey::generate(&ML_KEM_768).unwrap();
    let pk = sk.encapsulation_key().unwrap().key_bytes().unwrap();
    assert_eq!(pk.as_ref().len(), 1184);
    let key = EncapsulationKey::new(&ML_KEM_768, pk.as_ref()).unwrap();
    let (ct, secret) = key.encapsulate().unwrap();
    assert_eq!(ct.as_ref().len(), 1088);
    let recovered = sk.decapsulate(ct).unwrap();
    assert!(recovered.as_ref() == secret.as_ref());
}

#[cfg(feature = "rust")]
fn rust() {
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::Aead};
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let random = || {
        let mut b = [0; 32];
        getrandom::fill(&mut b).unwrap();
        b
    };
    let scalar = random();
    let point = x25519_dalek::x25519(scalar, x25519_dalek::X25519_BASEPOINT_BYTES);
    let shared = x25519_dalek::x25519(random(), point);
    assert!(shared != [0; 32]);
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(b"test").unwrap();
    mac.update(b"fixture");
    let tag = mac.clone().finalize().into_bytes();
    mac.verify_slice(&tag).unwrap();
    let mut bytes = [0; 32];
    hkdf::Hkdf::<Sha256>::new(Some(b"salt"), b"fixture")
        .expand(b"test", &mut bytes)
        .unwrap();
    std::hint::black_box(bytes);
    let cipher = ChaCha20Poly1305::new(&[1; 32].into());
    let data = cipher
        .encrypt(&[0; 12].into(), b"fixture".as_slice())
        .unwrap();
    assert_eq!(
        cipher.decrypt(&[0; 12].into(), data.as_slice()).unwrap(),
        b"fixture"
    );
    use ml_kem::{
        MlKem768,
        kem::{Decapsulate, Encapsulate, Kem, KeyExport},
    };
    let (sk, pk) = MlKem768::generate_keypair();
    assert_eq!(pk.to_bytes().len(), 1184);
    let (ct, secret) = pk.encapsulate();
    assert_eq!(ct.len(), 1088);
    assert!(sk.decapsulate(&ct) == secret);
}

fn main() {
    #[cfg(all(feature = "aws", feature = "rust"))]
    interop();
    #[cfg(feature = "aws")]
    aws();
    #[cfg(feature = "rust")]
    rust();
}

#[cfg(all(feature = "aws", feature = "rust"))]
fn interop() {
    use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_768};
    use ml_kem::{
        MlKem768,
        kem::{Decapsulate, Encapsulate, Kem, KeyExport, TryKeyInit},
    };
    let sk = DecapsulationKey::generate(&ML_KEM_768).unwrap();
    let pk = sk.encapsulation_key().unwrap().key_bytes().unwrap();
    let peer = ml_kem::ml_kem_768::EncapsulationKey::new_from_slice(pk.as_ref()).unwrap();
    let (ct, k) = peer.encapsulate();
    let k2 = sk.decapsulate(Ciphertext::from(ct.as_slice())).unwrap();
    assert!(k.as_slice() == k2.as_ref());

    let (sk, pk) = MlKem768::generate_keypair();
    let peer = EncapsulationKey::new(&ML_KEM_768, pk.to_bytes().as_slice()).unwrap();
    let (ct, k) = peer.encapsulate().unwrap();
    let ct = ml_kem::ml_kem_768::Ciphertext::try_from(ct.as_ref()).unwrap();
    assert!(k.as_ref() == sk.decapsulate(&ct).as_slice());
}

#[cfg(all(test, feature = "aws", feature = "rust"))]
mod vectors;

#[cfg(all(test, feature = "rust"))]
#[path = "../../../../crates/connect/src/draft/mod.rs"]
mod draft;
#[cfg(all(test, feature = "rust"))]
mod handshake;

// Public known answers only. No runtime credentials.
use aws_lc_rs::{aead, agreement as dh, kem};
use ml_kem::kem::Decapsulate;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
#[allow(deprecated)] // ACVP supplies the expanded 2400-byte private key.
fn acvp_86_to_95() {
    let cases: &[u8; 35200] = include_bytes!("../acvp.bin");
    for (i, row) in cases.as_chunks::<3520>().0.iter().enumerate() {
        let (dk, tail) = row.split_at(2400);
        let (ct, k) = tail.split_at(1088);
        #[cfg(feature = "crux")]
        {
            use libcrux_ml_kem::mlkem768::{MlKem768Ciphertext, MlKem768PrivateKey, portable};
            let sk = MlKem768PrivateKey::try_from(dk).unwrap();
            let c = MlKem768Ciphertext::try_from(ct).unwrap();
            assert!(portable::validate_private_key(&sk, &c));
            assert_eq!(
                portable::decapsulate(&sk, &c).as_slice(),
                k,
                "libcrux case {}",
                86 + i
            );
        }
        let aws = kem::DecapsulationKey::new(&kem::ML_KEM_768, dk).unwrap();
        let rust = ml_kem::DecapsulationKey768::from_expanded(&dk.try_into().unwrap()).unwrap();
        let ours = rust.decapsulate(&ct.try_into().unwrap());
        assert_eq!(ours.as_slice(), k, "RustCrypto case {}", 86 + i);
        let theirs = aws.decapsulate(kem::Ciphertext::from(ct)).unwrap();
        assert_eq!(theirs.as_ref(), k, "AWS-LC case {}", 86 + i);
        assert!(aws.decapsulate(kem::Ciphertext::from(&ct[..1087])).is_err());
    }
}

#[test]
fn rfc7748_section_6_1() {
    let a = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let b = hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    let expected = hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    let key = dh::PrivateKey::from_private_key(&dh::X25519, &a).unwrap();
    dh::agree(
        &key,
        dh::UnparsedPublicKey::new(&dh::X25519, &b),
        (),
        |got| {
            assert_eq!(got, expected);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        x25519_dalek::x25519(a.try_into().unwrap(), b.try_into().unwrap()).as_slice(),
        expected
    );
}

#[test]
fn rfc4231_case_1_and_rfc5869_a1() {
    use hmac::Mac;
    use sha2::Sha256;
    let tag = hex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    let mut mac = hmac::Hmac::<Sha256>::new_from_slice(&[11; 20]).unwrap();
    mac.update(b"Hi There");
    mac.verify_slice(&tag).unwrap();
    use aws_lc_rs::{hkdf as ak, hmac as ah};
    ah::verify(&ah::Key::new(ah::HMAC_SHA256, &[11; 20]), b"Hi There", &tag).unwrap();
    let salt = hex("000102030405060708090a0b0c");
    let info = hex("f0f1f2f3f4f5f6f7f8f9");
    let expected =
        hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
    let mut out = [0; 42];
    hkdf::Hkdf::<Sha256>::new(Some(&salt), &[11; 22])
        .expand(&info, &mut out)
        .unwrap();
    assert_eq!(out.as_slice(), expected);
    struct Len;
    impl ak::KeyType for Len {
        fn len(&self) -> usize {
            42
        }
    }
    out.fill(0);
    ak::Salt::new(ak::HKDF_SHA256, &salt)
        .extract(&[11; 22])
        .expand(&[&info], Len)
        .unwrap()
        .fill(&mut out)
        .unwrap();
    assert_eq!(out.as_slice(), expected);
}

#[test]
fn rfc8439_section_2_8_2() {
    use chacha20poly1305::{
        ChaCha20Poly1305, KeyInit,
        aead::{Aead, Payload},
    };
    let key: Vec<u8> = (128..=159).collect();
    let nonce = hex("070000004041424344454647");
    let aad = hex("50515253c0c1c2c3c4c5c6c7");
    let plain=b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let expected = hex(concat!(
        "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6",
        "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36",
        "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc",
        "3ff4def08e4b7a9de576d26586cec64b6116",
        "1ae10b594f09e26a7e902ecbd0600691"
    ));
    let rust = ChaCha20Poly1305::new_from_slice(&key).unwrap();
    let n = chacha20poly1305::Nonce::from_slice(&nonce);
    assert_eq!(
        rust.encrypt(
            n,
            Payload {
                msg: plain,
                aad: &aad
            }
        )
        .unwrap(),
        expected
    );
    let aws =
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).unwrap());
    let mut data = plain.to_vec();
    aws.seal_in_place_append_tag(
        aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
        aead::Aad::from(&aad),
        &mut data,
    )
    .unwrap();
    assert_eq!(data, expected);
    data[0] ^= 1;
    assert!(
        rust.decrypt(
            n,
            Payload {
                msg: &data,
                aad: &aad
            }
        )
        .is_err()
    );
    assert!(
        aws.open_in_place(
            aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
            aead::Aad::from(&aad),
            &mut data
        )
        .is_err()
    );
}

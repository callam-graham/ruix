// Test-only fixed ML-KEM-768 adapters. The caller supplies fresh OS entropy.
use super::{Result, Secret, Zeroize, Zeroizing};
#[cfg(feature = "crux")]
pub(super) use crux as selected;
#[cfg(not(feature = "crux"))]
pub(super) use rust as selected;

pub(super) mod rust {
    use super::*;
    use ml_kem::{
        DecapsulationKey768,
        kem::{Decapsulate, KeyExport, TryKeyInit},
    };
    pub fn generate(seed: &Zeroizing<[u8; 64]>) -> (DecapsulationKey768, [u8; 1184]) {
        let mut input = ml_kem::Seed::from(**seed);
        let dk = DecapsulationKey768::from_seed(input);
        input.as_mut_slice().zeroize();
        let pk = dk.encapsulation_key().to_bytes().into();
        (dk, pk)
    }
    pub fn encapsulate(bytes: &[u8], coins: &Secret) -> Result<([u8; 1088], Secret)> {
        let pk = ml_kem::ml_kem_768::EncapsulationKey::new_from_slice(bytes).map_err(|_| ())?;
        let mut input = ml_kem::B32::from(**coins);
        let (ct, mut ss) = pk.encapsulate_deterministic(&input);
        input.as_mut_slice().zeroize();
        let out = Secret::new(ss.into());
        ss.as_mut_slice().zeroize();
        Ok((ct.into(), out))
    }
    pub fn decapsulate(dk: DecapsulationKey768, bytes: &[u8]) -> Result<Secret> {
        let ct = ml_kem::ml_kem_768::Ciphertext::try_from(bytes).map_err(|_| ())?;
        let mut ss = dk.decapsulate(&ct);
        let out = Secret::new(ss.into());
        ss.as_mut_slice().zeroize();
        Ok(out)
    }
}
#[cfg(feature = "crux")]
pub(super) mod crux {
    use super::*;
    use libcrux_ml_kem::mlkem768::{
        MlKem768Ciphertext, MlKem768KeyPair, MlKem768PublicKey, portable,
    };
    pub fn generate(seed: &Zeroizing<[u8; 64]>) -> (MlKem768KeyPair, [u8; 1184]) {
        let pair = portable::generate_key_pair(**seed);
        let pk = *pair.pk();
        (pair, pk)
    }
    pub fn encapsulate(bytes: &[u8], coins: &Secret) -> Result<([u8; 1088], Secret)> {
        let pk = MlKem768PublicKey::try_from(bytes).map_err(|_| ())?;
        if !portable::validate_public_key(&pk) {
            return Err(());
        }
        let (ct, mut ss) = portable::encapsulate(&pk, **coins);
        let out = Secret::new(ss);
        ss.zeroize();
        Ok((*ct.as_slice(), out))
    }
    pub fn decapsulate(pair: MlKem768KeyPair, bytes: &[u8]) -> Result<Secret> {
        let ct = MlKem768Ciphertext::try_from(bytes).map_err(|_| ())?;
        Ok(Secret::new(portable::decapsulate(pair.private_key(), &ct)))
    }
}
#[cfg(feature = "crux")]
#[test]
fn matching_inputs_and_cross_decapsulation() {
    let mut os = |b: &mut [u8]| getrandom::fill(b).map_err(|_| ());
    let seed = super::random(&mut os).unwrap();
    let coins = super::random(&mut os).unwrap();
    let (a, pk) = rust::generate(&seed);
    let (b, other) = crux::generate(&seed);
    assert_eq!(pk, other);
    let (ct, k) = rust::encapsulate(&other, &coins).unwrap();
    let (ct2, k2) = crux::encapsulate(&pk, &coins).unwrap();
    assert_eq!(ct, ct2);
    assert!(k == k2);
    assert!(rust::decapsulate(a, &ct2).unwrap() == k2);
    assert!(crux::decapsulate(b, &ct).unwrap() == k);
    assert!(rust::encapsulate(&[255; 1184], &coins).is_err());
    assert!(crux::encapsulate(&[255; 1184], &coins).is_err());
}

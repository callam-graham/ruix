//! Hybrid post-quantum signatures for ruix: ML-DSA (FIPS 204) and Ed25519
//! together, valid only if both parts verify. A signature stays sound if
//! either algorithm holds, which covers both a future quantum computer
//! (Ed25519 falls) and a flaw in the young ML-DSA (ML-DSA falls).
//!
//! The construction is the IETF composite-signatures one, as OpenSSH 10.6
//! uses it for `ssh-mldsa44-ed25519` keys (`ssh-mldsa-eddsa.c`):
//!
//! - the message representative is `M' = Prefix || Label || len(ctx) ||
//!   ctx || SHA-512(message)`, with the prefix
//!   `CompositeAlgorithmSignatures2025` and a label naming the pair;
//! - the ML-DSA part signs `M'` with the label as its FIPS 204 context;
//!   the Ed25519 part signs `M'`;
//! - a public key is the ML-DSA key then the Ed25519 key, and a signature
//!   the ML-DSA signature then the Ed25519 signature;
//! - a secret key is two 32-byte seeds, ML-DSA's then Ed25519's.
//!
//! [`Variant::MlDsa44Ed25519`] interoperates with OpenSSH (channel commits,
//! SSH keys); [`Variant::MlDsa65Ed25519`] is the stronger pair ruix uses
//! for its own long-lived signatures (substitutes).
//!
//! ML-DSA comes from libcrux, whose arithmetic, NTT and serialization are
//! formally verified, and which OpenSSH embeds (as extracted C) for the
//! same algorithm.

pub mod wireguard;

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use libcrux_ml_dsa::{MLDSASignature, MLDSAVerificationKey, ml_dsa_44, ml_dsa_65};
use sha2::{Digest, Sha512};
use std::io::Read;

const PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const ED25519_PK: usize = 32;
const ED25519_SIG: usize = 64;
/// A secret key: the ML-DSA seed, then the Ed25519 seed.
pub const SECRET_KEY_BYTES: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("random source: {0}")]
    Random(#[from] std::io::Error),
    #[error("signing failed")]
    Signing,
}

pub type Result<T> = std::result::Result<T, Error>;

/// A pair of ML-DSA parameter set and Ed25519.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    MlDsa44Ed25519,
    MlDsa65Ed25519,
}

impl Variant {
    /// The composite label, also the ML-DSA context.
    pub fn label(self) -> &'static [u8] {
        match self {
            Variant::MlDsa44Ed25519 => b"COMPSIG-MLDSA44-Ed25519-SHA512",
            Variant::MlDsa65Ed25519 => b"COMPSIG-MLDSA65-Ed25519-SHA512",
        }
    }

    fn mldsa_pk(self) -> usize {
        match self {
            Variant::MlDsa44Ed25519 => 1312,
            Variant::MlDsa65Ed25519 => 1952,
        }
    }

    fn mldsa_sig(self) -> usize {
        match self {
            Variant::MlDsa44Ed25519 => 2420,
            Variant::MlDsa65Ed25519 => 3309,
        }
    }

    pub fn public_key_bytes(self) -> usize {
        self.mldsa_pk() + ED25519_PK
    }

    pub fn signature_bytes(self) -> usize {
        self.mldsa_sig() + ED25519_SIG
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// `M'`, what both parts sign.
fn representative(variant: Variant, message: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(PREFIX.len() + 32 + 1 + 64);
    m.extend_from_slice(PREFIX);
    m.extend_from_slice(variant.label());
    m.push(0); // empty context
    m.extend_from_slice(&Sha512::digest(message));
    m
}

/// A hybrid secret key.
#[derive(Clone)]
pub struct SecretKey {
    variant: Variant,
    seeds: [u8; SECRET_KEY_BYTES],
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretKey({:?})", self.variant)
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        // Best effort: the seeds are the whole key.
        for b in self.seeds.iter_mut() {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

/// A hybrid public key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PublicKey {
    variant: Variant,
    bytes: Vec<u8>,
}

impl SecretKey {
    /// A new key from the operating system's random source.
    pub fn generate(variant: Variant) -> Result<Self> {
        Ok(Self::from_seeds(variant, random::<SECRET_KEY_BYTES>()?))
    }

    pub fn from_seeds(variant: Variant, seeds: [u8; SECRET_KEY_BYTES]) -> Self {
        Self { variant, seeds }
    }

    pub fn seeds(&self) -> &[u8; SECRET_KEY_BYTES] {
        &self.seeds
    }

    pub fn variant(&self) -> Variant {
        self.variant
    }

    fn mldsa_seed(&self) -> [u8; 32] {
        self.seeds[..32].try_into().unwrap()
    }

    fn ed25519(&self) -> SigningKey {
        SigningKey::from_bytes(&self.seeds[32..].try_into().unwrap())
    }

    pub fn public(&self) -> PublicKey {
        let mut bytes = match self.variant {
            Variant::MlDsa44Ed25519 => ml_dsa_44::generate_key_pair(self.mldsa_seed())
                .verification_key
                .as_slice()
                .to_vec(),
            Variant::MlDsa65Ed25519 => ml_dsa_65::generate_key_pair(self.mldsa_seed())
                .verification_key
                .as_slice()
                .to_vec(),
        };
        bytes.extend_from_slice(self.ed25519().verifying_key().as_bytes());
        PublicKey {
            variant: self.variant,
            bytes,
        }
    }

    /// Sign `message`. ML-DSA signing is hedged with fresh randomness.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        let m = representative(self.variant, message);
        let label = self.variant.label();
        let rnd = random::<32>()?;
        let mut sig = match self.variant {
            Variant::MlDsa44Ed25519 => {
                let pair = ml_dsa_44::generate_key_pair(self.mldsa_seed());
                ml_dsa_44::sign(&pair.signing_key, &m, label, rnd)
                    .map_err(|_| Error::Signing)?
                    .as_slice()
                    .to_vec()
            }
            Variant::MlDsa65Ed25519 => {
                let pair = ml_dsa_65::generate_key_pair(self.mldsa_seed());
                ml_dsa_65::sign(&pair.signing_key, &m, label, rnd)
                    .map_err(|_| Error::Signing)?
                    .as_slice()
                    .to_vec()
            }
        };
        sig.extend_from_slice(&self.ed25519().sign(&m).to_bytes());
        Ok(sig)
    }
}

impl PublicKey {
    /// A public key from its bytes (ML-DSA key, then Ed25519 key).
    pub fn from_bytes(variant: Variant, bytes: &[u8]) -> Result<Self> {
        if bytes.len() != variant.public_key_bytes() {
            return Err(Error::Invalid("public key length"));
        }
        VerifyingKey::from_bytes(bytes[variant.mldsa_pk()..].try_into().unwrap())
            .map_err(|_| Error::Invalid("Ed25519 public key"))?;
        Ok(Self {
            variant,
            bytes: bytes.to_vec(),
        })
    }

    pub fn variant(&self) -> Variant {
        self.variant
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether `signature` is a valid hybrid signature of `message`: both
    /// the ML-DSA and the Ed25519 part must verify.
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
        let v = self.variant;
        if signature.len() != v.signature_bytes() {
            return false;
        }
        let m = representative(v, message);
        let (pq_sig, ed_sig) = signature.split_at(v.mldsa_sig());
        let (pq_pk, ed_pk) = self.bytes.split_at(v.mldsa_pk());
        let pq_ok = match v {
            Variant::MlDsa44Ed25519 => ml_dsa_44::verify(
                &MLDSAVerificationKey::new(pq_pk.try_into().unwrap()),
                &m,
                v.label(),
                &MLDSASignature::new(pq_sig.try_into().unwrap()),
            )
            .is_ok(),
            Variant::MlDsa65Ed25519 => ml_dsa_65::verify(
                &MLDSAVerificationKey::new(pq_pk.try_into().unwrap()),
                &m,
                v.label(),
                &MLDSASignature::new(pq_sig.try_into().unwrap()),
            )
            .is_ok(),
        };
        let ed_ok = VerifyingKey::from_bytes(ed_pk.try_into().unwrap())
            .and_then(|k| {
                k.verify_strict(
                    &m,
                    &ed25519_dalek::Signature::from_bytes(ed_sig.try_into().unwrap()),
                )
            })
            .is_ok();
        pq_ok && ed_ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_variants_sign_and_verify() {
        for v in [Variant::MlDsa44Ed25519, Variant::MlDsa65Ed25519] {
            let key = SecretKey::generate(v).unwrap();
            let public = key.public();
            assert_eq!(public.as_bytes().len(), v.public_key_bytes());
            let sig = key.sign(b"message").unwrap();
            assert_eq!(sig.len(), v.signature_bytes());
            assert!(public.verify(b"message", &sig));
            assert!(!public.verify(b"messagf", &sig));
            // Keys round-trip through their bytes and seeds.
            let again = SecretKey::from_seeds(v, *key.seeds());
            assert_eq!(again.public(), public);
            assert_eq!(PublicKey::from_bytes(v, public.as_bytes()).unwrap(), public);
        }
    }

    #[test]
    fn either_part_alone_is_not_enough() {
        let v = Variant::MlDsa65Ed25519;
        let key = SecretKey::generate(v).unwrap();
        let public = key.public();
        let sig = key.sign(b"m").unwrap();
        let split = sig.len() - 64;
        // A broken Ed25519 part fails even with a good ML-DSA part.
        let mut bad = sig.clone();
        bad[split + 5] ^= 1;
        assert!(!public.verify(b"m", &bad));
        // A broken ML-DSA part fails even with a good Ed25519 part.
        let mut bad = sig.clone();
        bad[100] ^= 1;
        assert!(!public.verify(b"m", &bad));
        // A signature from another key's Ed25519 half does not mix in.
        let other = SecretKey::generate(v).unwrap().sign(b"m").unwrap();
        let mut mixed = sig[..split].to_vec();
        mixed.extend_from_slice(&other[split..]);
        assert!(!public.verify(b"m", &mixed));
        // The variants do not verify each other's signatures.
        let k44 = SecretKey::from_seeds(Variant::MlDsa44Ed25519, *key.seeds());
        assert!(!k44.public().verify(b"m", &sig));
    }
}

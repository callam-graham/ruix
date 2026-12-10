//! Signing keys for substitutes: hybrid post-quantum keys, ML-DSA-65 and
//! Ed25519 together (`ruix-crypto`), whose signatures are valid only if
//! both parts verify. A key has a name (for example `ruix-github-2`), so
//! clients can tell which of their trusted keys signed a document and keys
//! can be rotated.
//!
//! Text forms, one line each:
//! - public key: `<name>:mldsa65-ed25519:<base64 of the public key>`
//! - secret key: `<name>:mldsa65-ed25519:<base64 of the two 32-byte seeds>`
//! - signature: `<name>:<base64>`; the trusted key of that name says which
//!   algorithm it is.
//!
//! Classical Ed25519 keys (`<name>:<base64>`, before 2026-12) are refused.
//! [`migrate_legacy`] checks an old Ed25519 signature, only so documents
//! signed with such a key can be re-signed with a hybrid one.

use crate::{Error, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ruix_crypto::Variant;

const ALGORITHM: &str = "mldsa65-ed25519";
const VARIANT: Variant = Variant::MlDsa65Ed25519;

fn check_key_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(Error::Key(format!("invalid key name {name:?}")))
    }
}

/// `<name>:<algorithm>:<base64>` into the name and bytes.
fn split(text: &str) -> Result<(&str, Vec<u8>)> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let (name, b64) = match parts.as_slice() {
        [name, algorithm, b64] if *algorithm == ALGORITHM => (*name, *b64),
        [_, algorithm, _] => {
            return Err(Error::Key(format!(
                "unsupported key algorithm {algorithm:?}: expected {ALGORITHM}"
            )));
        }
        [_, _] => {
            return Err(Error::Key(
                "a classical Ed25519 key: substitute keys must be post-quantum (generate one with `ruix substitute-key generate`)".into(),
            ));
        }
        _ => return Err(Error::Key(format!("expected <name>:{ALGORITHM}:<base64>"))),
    };
    check_key_name(name)?;
    let bytes = STANDARD
        .decode(b64)
        .map_err(|e| Error::Key(format!("bad base64: {e}")))?;
    Ok((name, bytes))
}

#[derive(Clone)]
pub struct SecretKey {
    pub name: String,
    key: ruix_crypto::SecretKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub name: String,
    key: ruix_crypto::PublicKey,
}

impl SecretKey {
    /// A new key from the operating system's random source.
    pub fn generate(name: &str) -> Result<Self> {
        check_key_name(name)?;
        Ok(Self {
            name: name.to_string(),
            key: ruix_crypto::SecretKey::generate(VARIANT)
                .map_err(|e| Error::Key(e.to_string()))?,
        })
    }

    pub fn parse(text: &str) -> Result<Self> {
        let (name, bytes) = split(text)?;
        let seeds: [u8; ruix_crypto::SECRET_KEY_BYTES] = bytes
            .try_into()
            .map_err(|_| Error::Key("secret key has the wrong length".into()))?;
        Ok(Self {
            name: name.to_string(),
            key: ruix_crypto::SecretKey::from_seeds(VARIANT, seeds),
        })
    }

    pub fn to_text(&self) -> String {
        format!(
            "{}:{ALGORITHM}:{}",
            self.name,
            STANDARD.encode(self.key.seeds())
        )
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            name: self.name.clone(),
            key: self.key.public(),
        }
    }

    /// Sign `message`; the result is `<name>:<base64 signature>`.
    pub fn sign(&self, message: &[u8]) -> Result<String> {
        let signature = self
            .key
            .sign(message)
            .map_err(|e| Error::Key(e.to_string()))?;
        Ok(format!("{}:{}", self.name, STANDARD.encode(signature)))
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretKey({})", self.name)
    }
}

impl PublicKey {
    pub fn parse(text: &str) -> Result<Self> {
        let (name, bytes) = split(text)?;
        let key = ruix_crypto::PublicKey::from_bytes(VARIANT, &bytes)
            .map_err(|e| Error::Key(format!("not a {ALGORITHM} public key: {e}")))?;
        Ok(Self {
            name: name.to_string(),
            key,
        })
    }

    pub fn to_text(&self) -> String {
        format!(
            "{}:{ALGORITHM}:{}",
            self.name,
            STANDARD.encode(self.key.as_bytes())
        )
    }
}

/// True if `signature` (`<name>:<base64>`) is a valid signature of
/// `message` by the trusted key of that name.
pub fn verify(message: &[u8], signature: &str, trusted: &[PublicKey]) -> bool {
    let Some((name, b64)) = signature.split_once(':') else {
        return false;
    };
    let Ok(bytes) = STANDARD.decode(b64) else {
        return false;
    };
    trusted
        .iter()
        .filter(|k| k.name == name)
        .any(|k| k.key.verify(message, &bytes))
}

/// For re-signing only: true if `signature` (`<name>:<base64>`) is a valid
/// classical Ed25519 signature of `message` by `legacy_key`
/// (`<name>:<base64 of the 32-byte key>`, the pre-2026-12 format).
pub fn migrate_legacy(message: &[u8], signature: &str, legacy_key: &str) -> Result<bool> {
    let (key_name, key_b64) = legacy_key
        .trim()
        .split_once(':')
        .ok_or_else(|| Error::Key("expected a legacy <name>:<base64> key".into()))?;
    let key: [u8; 32] = STANDARD
        .decode(key_b64)
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| Error::Key("legacy key must be 32 bytes".into()))?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key)
        .map_err(|e| Error::Key(format!("legacy key: {e}")))?;
    let Some((name, b64)) = signature.split_once(':') else {
        return Ok(false);
    };
    let Some(bytes) = STANDARD
        .decode(b64)
        .ok()
        .and_then(|b| <[u8; 64]>::try_from(b).ok())
    else {
        return Ok(false);
    };
    Ok(name == key_name
        && key
            .verify_strict(message, &ed25519_dalek::Signature::from_bytes(&bytes))
            .is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_through_text_and_verify() {
        let secret = SecretKey::generate("test-1").unwrap();
        let secret2 = SecretKey::parse(&secret.to_text()).unwrap();
        let public = PublicKey::parse(&secret.public().to_text()).unwrap();
        assert_eq!(public, secret2.public());
        assert!(public.to_text().starts_with("test-1:mldsa65-ed25519:"));
        let sig = secret2.sign(b"message").unwrap();
        assert!(sig.starts_with("test-1:"));
        assert!(verify(b"message", &sig, &[public.clone()]));
        assert!(!verify(b"other", &sig, &[public.clone()]));
    }

    #[test]
    fn only_a_trusted_key_with_the_signatures_name_counts() {
        let a = SecretKey::generate("a").unwrap();
        let b = SecretKey::generate("b").unwrap();
        let sig = a.sign(b"m").unwrap();
        assert!(!verify(b"m", &sig, &[b.public()]));
        // A different key under the signer's name does not verify either.
        let impostor = SecretKey::generate("a").unwrap();
        assert!(!verify(b"m", &sig, &[impostor.public()]));
        assert!(!verify(b"m", "a:not-base64!", &[a.public()]));
        assert!(!verify(b"m", "no-colon", &[a.public()]));
    }

    #[test]
    fn malformed_and_classical_keys_are_refused() {
        assert!(PublicKey::parse("name").is_err());
        assert!(PublicKey::parse("bad name:mldsa65-ed25519:AAAA").is_err());
        assert!(PublicKey::parse("n:mldsa65-ed25519:AAAA").is_err());
        assert!(PublicKey::parse("n:rsa:AAAA").is_err());
        assert!(SecretKey::generate("").is_err());
        // The pre-2026-12 Ed25519 form.
        let classical = format!("ruix-github-1:{}", STANDARD.encode([1u8; 32]));
        let err = PublicKey::parse(&classical).unwrap_err().to_string();
        assert!(err.contains("post-quantum"), "{err}");
    }

    #[test]
    fn legacy_signatures_can_be_checked_for_re_signing() {
        use ed25519_dalek::Signer;
        let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        let public = format!("old-1:{}", STANDARD.encode(key.verifying_key().to_bytes()));
        let sig = format!("old-1:{}", STANDARD.encode(key.sign(b"doc").to_bytes()));
        assert!(migrate_legacy(b"doc", &sig, &public).unwrap());
        assert!(!migrate_legacy(b"other", &sig, &public).unwrap());
        let renamed = sig.replacen("old-1", "old-2", 1);
        assert!(!migrate_legacy(b"doc", &renamed, &public).unwrap());
    }
}

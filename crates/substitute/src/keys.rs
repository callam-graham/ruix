//! Ed25519 signing keys for substitutes. A key has a name (for example
//! `github-ci-1`), so clients can tell which of their trusted keys signed a
//! document and keys can be rotated.
//!
//! Text forms, one line each:
//! - public key: `<name>:<base64 of the 32-byte verifying key>`
//! - secret key: `<name>:<base64 of the 32-byte seed>`

use crate::{Error, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::io::Read;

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

fn split(text: &str) -> Result<(&str, [u8; 32])> {
    let (name, b64) = text
        .trim()
        .split_once(':')
        .ok_or_else(|| Error::Key("expected <name>:<base64>".into()))?;
    check_key_name(name)?;
    let bytes = STANDARD
        .decode(b64)
        .map_err(|e| Error::Key(format!("bad base64: {e}")))?;
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| Error::Key("expected 32 bytes".into()))?;
    Ok((name, bytes))
}

#[derive(Clone)]
pub struct SecretKey {
    pub name: String,
    key: SigningKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub name: String,
    key: VerifyingKey,
}

impl SecretKey {
    /// A new key from the operating system's random source.
    pub fn generate(name: &str) -> Result<Self> {
        check_key_name(name)?;
        let mut seed = [0u8; 32];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
        Ok(Self {
            name: name.to_string(),
            key: SigningKey::from_bytes(&seed),
        })
    }

    pub fn parse(text: &str) -> Result<Self> {
        let (name, seed) = split(text)?;
        Ok(Self {
            name: name.to_string(),
            key: SigningKey::from_bytes(&seed),
        })
    }

    pub fn to_text(&self) -> String {
        format!("{}:{}", self.name, STANDARD.encode(self.key.to_bytes()))
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            name: self.name.clone(),
            key: self.key.verifying_key(),
        }
    }

    /// Sign `message`; the result is `<name>:<base64 signature>`.
    pub fn sign(&self, message: &[u8]) -> String {
        format!(
            "{}:{}",
            self.name,
            STANDARD.encode(self.key.sign(message).to_bytes())
        )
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
        let key = VerifyingKey::from_bytes(&bytes)
            .map_err(|e| Error::Key(format!("not an Ed25519 public key: {e}")))?;
        Ok(Self {
            name: name.to_string(),
            key,
        })
    }

    pub fn to_text(&self) -> String {
        format!("{}:{}", self.name, STANDARD.encode(self.key.to_bytes()))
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
    let Ok(sig) = Signature::from_slice(&bytes) else {
        return false;
    };
    trusted
        .iter()
        .filter(|k| k.name == name)
        .any(|k| k.key.verify_strict(message, &sig).is_ok())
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
        let sig = secret2.sign(b"message");
        assert!(sig.starts_with("test-1:"));
        assert!(verify(b"message", &sig, &[public.clone()]));
        assert!(!verify(b"other", &sig, &[public.clone()]));
    }

    #[test]
    fn only_a_trusted_key_with_the_signatures_name_counts() {
        let a = SecretKey::generate("a").unwrap();
        let b = SecretKey::generate("b").unwrap();
        let sig = a.sign(b"m");
        assert!(!verify(b"m", &sig, &[b.public()]));
        // A different key under the signer's name does not verify either.
        let impostor = SecretKey::generate("a").unwrap();
        assert!(!verify(b"m", &sig, &[impostor.public()]));
        assert!(!verify(b"m", "a:not-base64!", &[a.public()]));
        assert!(!verify(b"m", "no-colon", &[a.public()]));
    }

    #[test]
    fn malformed_keys_are_refused() {
        assert!(PublicKey::parse("name").is_err());
        assert!(PublicKey::parse("bad name:AAAA").is_err());
        assert!(PublicKey::parse("n:AAAA").is_err());
        assert!(SecretKey::generate("").is_err());
    }
}

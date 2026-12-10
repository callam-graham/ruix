//! OpenSSH signatures (`ssh-keygen -Y sign`, the format Git writes for
//! commits signed with `gpg.format=ssh`), restricted to two key types:
//! `ssh-mldsa44-ed25519`, OpenSSH 10.6's hybrid post-quantum keys
//! (ML-DSA-44 and Ed25519, both of which must verify; see `ruix-crypto`),
//! and plain `ssh-ed25519`, which only channels introduced before the
//! post-quantum migration still accept.
//!
//! The armored blob is `"SSHSIG"`, a version, the public key, a namespace,
//! a reserved string, a hash algorithm and the signature. The signature
//! covers `"SSHSIG"`, the namespace, the reserved string, the hash
//! algorithm and the hash of the message (PROTOCOL.sshsig in OpenSSH).

use crate::{Error, Result};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use ruix_crypto::Variant;
use sha2::{Digest, Sha256, Sha512};

const ED25519: &str = "ssh-ed25519";
const MLDSA44_ED25519: &str = "ssh-mldsa44-ed25519";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";

/// A public key in OpenSSH form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshKey {
    Ed25519([u8; 32]),
    MlDsa44Ed25519(ruix_crypto::PublicKey),
}

impl SshKey {
    /// Parse `<type> <base64> [comment]`.
    pub fn parse(line: &str) -> Result<Self> {
        let mut words = line.split_whitespace();
        let (Some(kind), Some(b64)) = (words.next(), words.next()) else {
            return Err(Error::Key(format!(
                "expected `<key type> <base64>`: {line}"
            )));
        };
        let blob = STANDARD
            .decode(b64)
            .map_err(|e| Error::Key(format!("bad base64: {e}")))?;
        let key = Self::from_blob(&blob)?;
        if key.kind() != kind {
            return Err(Error::Key(format!(
                "key type {kind} does not match its key ({})",
                key.kind()
            )));
        }
        Ok(key)
    }

    fn kind(&self) -> &'static str {
        match self {
            SshKey::Ed25519(_) => ED25519,
            SshKey::MlDsa44Ed25519(_) => MLDSA44_ED25519,
        }
    }

    /// Whether the key is post-quantum (hybrid).
    pub fn is_post_quantum(&self) -> bool {
        matches!(self, SshKey::MlDsa44Ed25519(_))
    }

    fn from_blob(blob: &[u8]) -> Result<Self> {
        let mut r = Reader(blob);
        let kind = r.string()?;
        let bytes = r.string()?;
        r.end()?;
        match kind {
            k if k == ED25519.as_bytes() => {
                let key: [u8; 32] = bytes
                    .try_into()
                    .map_err(|_| Error::Key("Ed25519 key must be 32 bytes".into()))?;
                VerifyingKey::from_bytes(&key)
                    .map_err(|e| Error::Key(format!("invalid key: {e}")))?;
                Ok(SshKey::Ed25519(key))
            }
            k if k == MLDSA44_ED25519.as_bytes() => {
                ruix_crypto::PublicKey::from_bytes(Variant::MlDsa44Ed25519, bytes)
                    .map(SshKey::MlDsa44Ed25519)
                    .map_err(|e| Error::Key(format!("invalid {MLDSA44_ED25519} key: {e}")))
            }
            other => Err(Error::Key(format!(
                "unsupported key type {}: only {MLDSA44_ED25519} and {ED25519} are accepted",
                String::from_utf8_lossy(other)
            ))),
        }
    }

    fn blob(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_string(&mut out, self.kind().as_bytes());
        match self {
            SshKey::Ed25519(key) => put_string(&mut out, key),
            SshKey::MlDsa44Ed25519(key) => put_string(&mut out, key.as_bytes()),
        }
        out
    }

    /// Whether `signature` (the algorithm's raw signature) is valid for
    /// `signed` under this key.
    fn verify_raw(&self, signed: &[u8], signature: &[u8]) -> bool {
        match self {
            SshKey::Ed25519(key) => {
                let Ok(bytes) = <[u8; 64]>::try_from(signature) else {
                    return false;
                };
                VerifyingKey::from_bytes(key)
                    .and_then(|k| k.verify_strict(signed, &Signature::from_bytes(&bytes)))
                    .is_ok()
            }
            SshKey::MlDsa44Ed25519(key) => key.verify(signed, signature),
        }
    }

    /// The OpenSSH fingerprint, `SHA256:<base64>` (as `ssh-keygen -l`).
    pub fn fingerprint(&self) -> String {
        format!(
            "SHA256:{}",
            STANDARD_NO_PAD.encode(Sha256::digest(self.blob()))
        )
    }

    /// `<type> <base64>`.
    pub fn to_openssh(&self) -> String {
        format!("{} {}", self.kind(), STANDARD.encode(self.blob()))
    }
}

/// Verify an armored SSH signature over `message` in `namespace`; return
/// the signing key.
pub fn verify(armored: &str, namespace: &str, message: &[u8]) -> Result<SshKey> {
    let text = armored.trim();
    let body = text
        .strip_prefix(BEGIN)
        .and_then(|t| t.strip_suffix(END))
        .ok_or_else(|| Error::Signature("not an SSH signature".into()))?;
    let b64: String = body.split_whitespace().collect();
    let blob = STANDARD
        .decode(b64)
        .map_err(|e| Error::Signature(format!("bad base64: {e}")))?;
    let mut r = Reader(&blob);
    if r.take(6)? != b"SSHSIG" {
        return Err(Error::Signature("missing SSHSIG magic".into()));
    }
    let version = u32::from_be_bytes(r.take(4)?.try_into().unwrap());
    if version != 1 {
        return Err(Error::Signature(format!("unsupported version {version}")));
    }
    let key = SshKey::from_blob(r.string()?)?;
    let signed_namespace = r.string()?;
    let reserved = r.string()?;
    let hash = r.string()?;
    let mut sig = Reader(r.string()?);
    r.end()?;
    if signed_namespace != namespace.as_bytes() {
        return Err(Error::Signature(format!(
            "signature namespace is {:?}, not {namespace:?}",
            String::from_utf8_lossy(signed_namespace)
        )));
    }
    let digest = match hash {
        b"sha512" => Sha512::digest(message).to_vec(),
        b"sha256" => Sha256::digest(message).to_vec(),
        other => {
            return Err(Error::Signature(format!(
                "unsupported hash {}",
                String::from_utf8_lossy(other)
            )));
        }
    };
    if sig.string()? != key.kind().as_bytes() {
        return Err(Error::Signature(format!(
            "signature algorithm does not match the {} key",
            key.kind()
        )));
    }
    let bytes = sig.string()?;
    sig.end()?;
    let mut signed = b"SSHSIG".to_vec();
    put_string(&mut signed, namespace.as_bytes());
    put_string(&mut signed, reserved);
    put_string(&mut signed, hash);
    put_string(&mut signed, &digest);
    if !key.verify_raw(&signed, bytes) {
        return Err(Error::Signature("signature does not verify".into()));
    }
    Ok(key)
}

fn put_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(Error::Signature("truncated SSH data".into()));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn string(&mut self) -> Result<&'a [u8]> {
        let len = u32::from_be_bytes(self.take(4)?.try_into().unwrap()) as usize;
        self.take(len)
    }
    fn end(&self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Signature("trailing SSH data".into()))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    /// A key the tests can sign with.
    pub(crate) enum TestKey {
        Ed25519(SigningKey),
        Hybrid(ruix_crypto::SecretKey),
    }

    impl TestKey {
        pub(crate) fn public(&self) -> SshKey {
            match self {
                TestKey::Ed25519(k) => SshKey::Ed25519(k.verifying_key().to_bytes()),
                TestKey::Hybrid(k) => SshKey::MlDsa44Ed25519(k.public()),
            }
        }
        fn raw_sign(&self, signed: &[u8]) -> Vec<u8> {
            match self {
                TestKey::Ed25519(k) => k.sign(signed).to_bytes().to_vec(),
                TestKey::Hybrid(k) => k.sign(signed).unwrap(),
            }
        }
    }

    pub(crate) fn sign(key: &SigningKey, namespace: &str, message: &[u8]) -> String {
        sign_with(&TestKey::Ed25519(key.clone()), namespace, message)
    }

    pub(crate) fn sign_with(key: &TestKey, namespace: &str, message: &[u8]) -> String {
        let public = key.public();
        let digest = Sha512::digest(message);
        let mut signed = b"SSHSIG".to_vec();
        put_string(&mut signed, namespace.as_bytes());
        put_string(&mut signed, b"");
        put_string(&mut signed, b"sha512");
        put_string(&mut signed, &digest);
        let signature = key.raw_sign(&signed);
        let mut sig = Vec::new();
        put_string(&mut sig, public.kind().as_bytes());
        put_string(&mut sig, &signature);
        let mut blob = b"SSHSIG".to_vec();
        blob.extend_from_slice(&1u32.to_be_bytes());
        put_string(&mut blob, &public.blob());
        put_string(&mut blob, namespace.as_bytes());
        put_string(&mut blob, b"");
        put_string(&mut blob, b"sha512");
        put_string(&mut blob, &sig);
        format!("{BEGIN}\n{}\n{END}\n", STANDARD.encode(blob))
    }

    #[test]
    fn signatures_verify_only_for_their_message_namespace_and_key() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let armored = sign(&key, "git", b"tree abc\n");
        let signer = verify(&armored, "git", b"tree abc\n").unwrap();
        assert_eq!(signer, SshKey::Ed25519(key.verifying_key().to_bytes()));
        assert!(!signer.is_post_quantum());
        assert!(verify(&armored, "git", b"tree abd\n").is_err());
        assert!(verify(&armored, "file", b"tree abc\n").is_err());
        let round = SshKey::parse(&signer.to_openssh()).unwrap();
        assert_eq!(round, signer);
        assert!(signer.fingerprint().starts_with("SHA256:"));
        assert!(SshKey::parse("ssh-rsa AAAAB3NzaC1yc2E=").is_err());
    }

    /// A signature made by OpenSSH 10.6p2 (as ruix builds it) with
    /// `ssh-keygen -t mldsa44-ed25519` and `ssh-keygen -Y sign -n git`.
    #[test]
    fn openssh_hybrid_signatures_verify() {
        let key = SshKey::parse(include_str!("../tests/data/mldsa44-ed25519.pub")).unwrap();
        assert!(key.is_post_quantum());
        assert_eq!(
            key.fingerprint(),
            include_str!("../tests/data/mldsa44-ed25519.fingerprint").trim()
        );
        let armored = include_str!("../tests/data/mldsa44-ed25519.msg.sig");
        let message = include_bytes!("../tests/data/mldsa44-ed25519.msg");
        let signer = verify(armored, "git", message).unwrap();
        assert_eq!(signer, key);
        assert!(verify(armored, "git", b"tree 1235\n").is_err());
        assert!(verify(armored, "file", message).is_err());
        assert_eq!(SshKey::parse(&key.to_openssh()).unwrap(), key);
    }
}

//! OpenSSH signatures (`ssh-keygen -Y sign`, the format Git writes for
//! commits signed with `gpg.format=ssh`), restricted to Ed25519 keys.
//!
//! The armored blob is `"SSHSIG"`, a version, the public key, a namespace,
//! a reserved string, a hash algorithm and the signature. The signature
//! covers `"SSHSIG"`, the namespace, the reserved string, the hash
//! algorithm and the hash of the message (PROTOCOL.sshsig in OpenSSH).

use crate::{Error, Result};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};

const ED25519: &str = "ssh-ed25519";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";

/// An Ed25519 public key in OpenSSH form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKey {
    key: [u8; 32],
}

impl SshKey {
    /// Parse `ssh-ed25519 <base64> [comment]`.
    pub fn parse(line: &str) -> Result<Self> {
        let mut words = line.split_whitespace();
        let (Some(kind), Some(b64)) = (words.next(), words.next()) else {
            return Err(Error::Key(format!("expected `{ED25519} <base64>`: {line}")));
        };
        if kind != ED25519 {
            return Err(Error::Key(format!(
                "unsupported key type {kind}: only {ED25519} is accepted"
            )));
        }
        let blob = STANDARD
            .decode(b64)
            .map_err(|e| Error::Key(format!("bad base64: {e}")))?;
        let key = Self::from_blob(&blob)?;
        Ok(key)
    }

    fn from_blob(blob: &[u8]) -> Result<Self> {
        let mut r = Reader(blob);
        let kind = r.string()?;
        if kind != ED25519.as_bytes() {
            return Err(Error::Key(format!(
                "unsupported key type {}: only {ED25519} is accepted",
                String::from_utf8_lossy(kind)
            )));
        }
        let key: [u8; 32] = r
            .string()?
            .try_into()
            .map_err(|_| Error::Key("Ed25519 key must be 32 bytes".into()))?;
        r.end()?;
        VerifyingKey::from_bytes(&key).map_err(|e| Error::Key(format!("invalid key: {e}")))?;
        Ok(Self { key })
    }

    fn blob(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_string(&mut out, ED25519.as_bytes());
        put_string(&mut out, &self.key);
        out
    }

    /// The OpenSSH fingerprint, `SHA256:<base64>` (as `ssh-keygen -l`).
    pub fn fingerprint(&self) -> String {
        format!(
            "SHA256:{}",
            STANDARD_NO_PAD.encode(Sha256::digest(self.blob()))
        )
    }

    /// `ssh-ed25519 <base64>`.
    pub fn to_openssh(&self) -> String {
        format!("{ED25519} {}", STANDARD.encode(self.blob()))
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
    if sig.string()? != ED25519.as_bytes() {
        return Err(Error::Signature("signature is not Ed25519".into()));
    }
    let bytes: [u8; 64] = sig
        .string()?
        .try_into()
        .map_err(|_| Error::Signature("Ed25519 signature must be 64 bytes".into()))?;
    sig.end()?;
    let mut signed = b"SSHSIG".to_vec();
    put_string(&mut signed, namespace.as_bytes());
    put_string(&mut signed, reserved);
    put_string(&mut signed, hash);
    put_string(&mut signed, &digest);
    VerifyingKey::from_bytes(&key.key)
        .and_then(|k| k.verify_strict(&signed, &Signature::from_bytes(&bytes)))
        .map_err(|_| Error::Signature("signature does not verify".into()))?;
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
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) fn sign(key: &SigningKey, namespace: &str, message: &[u8]) -> String {
        let public = SshKey {
            key: key.verifying_key().to_bytes(),
        };
        let digest = Sha512::digest(message);
        let mut signed = b"SSHSIG".to_vec();
        put_string(&mut signed, namespace.as_bytes());
        put_string(&mut signed, b"");
        put_string(&mut signed, b"sha512");
        put_string(&mut signed, &digest);
        let signature = key.sign(&signed).to_bytes();
        let mut sig = Vec::new();
        put_string(&mut sig, ED25519.as_bytes());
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
        assert_eq!(signer.key, key.verifying_key().to_bytes());
        assert!(verify(&armored, "git", b"tree abd\n").is_err());
        assert!(verify(&armored, "file", b"tree abc\n").is_err());
        let round = SshKey::parse(&signer.to_openssh()).unwrap();
        assert_eq!(round, signer);
        assert!(signer.fingerprint().starts_with("SHA256:"));
        assert!(SshKey::parse("ssh-rsa AAAAB3NzaC1yc2E=").is_err());
    }
}

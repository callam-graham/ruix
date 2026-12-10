//! The signed info document for one substitutable output, a line-based
//! text format (like Nix's narinfo):
//!
//! ```text
//! ruix-substitute-info-v1
//! path: /ruix/store/<hash>-<name>
//! derivation: <derivation key>
//! output: out
//! content-hash: <hex sha256 of the ruix-tree-v1 stream>
//! reference: /ruix/store/...          (zero or more, sorted)
//! compression: zstd
//! archive-size: <bytes of the compressed archive>
//! part: <hex sha256> <bytes>          (one or more, in order)
//! signature: <key name>:<base64>      (one or more)
//! ```
//!
//! The signed message is every line before the first `signature:` line,
//! each followed by a newline. Parsing is strict: fields must appear in this
//! order, so a document has exactly one text and one signed message.

use crate::keys::{self, PublicKey, SecretKey};
use crate::{Error, Result};

pub const HEADER: &str = "ruix-substitute-info-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub path: String,
    pub derivation: String,
    pub output: String,
    pub content_hash: String,
    pub references: Vec<String>,
    pub compression: String,
    pub archive_size: u64,
    pub parts: Vec<Part>,
    pub signatures: Vec<String>,
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_value(field: &str, value: &str) -> Result<()> {
    if value.is_empty() || value.contains('\n') || value.contains('\r') {
        return Err(Error::Info(format!("invalid {field} value")));
    }
    Ok(())
}

impl Info {
    /// The signed message: the document without its signature lines.
    pub fn message(&self) -> Result<String> {
        for (field, value) in [
            ("path", &self.path),
            ("derivation", &self.derivation),
            ("output", &self.output),
            ("compression", &self.compression),
        ] {
            check_value(field, value)?;
        }
        if !self.path.starts_with("/ruix/store/") {
            return Err(Error::Info("path is outside /ruix/store".into()));
        }
        if !is_hex_sha256(&self.content_hash) {
            return Err(Error::Info("content-hash is not a hex sha256".into()));
        }
        let mut refs = self.references.clone();
        refs.sort();
        refs.dedup();
        if refs != self.references {
            return Err(Error::Info("references must be sorted and unique".into()));
        }
        if self.parts.is_empty() {
            return Err(Error::Info("no archive parts".into()));
        }
        let total: u64 = self.parts.iter().map(|p| p.size).sum();
        if total != self.archive_size {
            return Err(Error::Info("parts do not add up to archive-size".into()));
        }
        let mut m = format!(
            "{HEADER}\npath: {}\nderivation: {}\noutput: {}\ncontent-hash: {}\n",
            self.path, self.derivation, self.output, self.content_hash
        );
        for r in &self.references {
            check_value("reference", r)?;
            m.push_str(&format!("reference: {r}\n"));
        }
        m.push_str(&format!(
            "compression: {}\narchive-size: {}\n",
            self.compression, self.archive_size
        ));
        for p in &self.parts {
            if !is_hex_sha256(&p.sha256) {
                return Err(Error::Info("part hash is not a hex sha256".into()));
            }
            m.push_str(&format!("part: {} {}\n", p.sha256, p.size));
        }
        Ok(m)
    }

    pub fn to_text(&self) -> Result<String> {
        let mut text = self.message()?;
        for s in &self.signatures {
            check_value("signature", s)?;
            text.push_str(&format!("signature: {s}\n"));
        }
        Ok(text)
    }

    /// Add a signature by `key`.
    pub fn sign(&mut self, key: &SecretKey) -> Result<()> {
        let sig = key.sign(self.message()?.as_bytes())?;
        self.signatures.push(sig);
        Ok(())
    }

    /// Re-sign a document signed by the classical `legacy_key`
    /// (`<name>:<base64>`, before 2026-12) with `key`: the legacy
    /// signature must verify, and is replaced.
    pub fn resign(&mut self, legacy_key: &str, key: &SecretKey) -> Result<()> {
        let message = self.message()?;
        let mut valid = false;
        for s in &self.signatures {
            valid |= keys::migrate_legacy(message.as_bytes(), s, legacy_key)?;
        }
        if !valid {
            return Err(Error::Untrusted);
        }
        self.signatures.clear();
        self.sign(key)
    }

    /// Succeeds if a trusted key signed this document.
    pub fn verify(&self, trusted: &[PublicKey]) -> Result<()> {
        let message = self.message()?;
        if self
            .signatures
            .iter()
            .any(|s| keys::verify(message.as_bytes(), s, trusted))
        {
            Ok(())
        } else {
            Err(Error::Untrusted)
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let bad = |what: &str| Error::Info(what.to_string());
        if !text.ends_with('\n') {
            return Err(bad("missing final newline"));
        }
        let mut lines = text[..text.len() - 1].split('\n').peekable();
        if lines.next() != Some(HEADER) {
            return Err(bad("not a ruix-substitute-info-v1 document"));
        }
        let mut field = |name: &str| -> Result<String> {
            let line = lines
                .next()
                .ok_or_else(|| bad(&format!("missing {name}")))?;
            line.strip_prefix(&format!("{name}: "))
                .map(str::to_string)
                .ok_or_else(|| bad(&format!("expected {name}")))
        };
        let path = field("path")?;
        let derivation = field("derivation")?;
        let output = field("output")?;
        let content_hash = field("content-hash")?;
        let mut references = Vec::new();
        let mut parts = Vec::new();
        let mut signatures = Vec::new();
        let mut rest = lines;
        while let Some(r) = rest.peek().and_then(|l| l.strip_prefix("reference: ")) {
            references.push(r.to_string());
            rest.next();
        }
        let compression = rest
            .next()
            .and_then(|l| l.strip_prefix("compression: "))
            .ok_or_else(|| bad("expected compression"))?
            .to_string();
        let archive_size = rest
            .next()
            .and_then(|l| l.strip_prefix("archive-size: "))
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| bad("expected archive-size"))?;
        while let Some(p) = rest.peek().and_then(|l| l.strip_prefix("part: ")) {
            let (sha256, size) = p.split_once(' ').ok_or_else(|| bad("bad part"))?;
            let size = size.parse().map_err(|_| bad("bad part size"))?;
            parts.push(Part {
                sha256: sha256.to_string(),
                size,
            });
            rest.next();
        }
        for line in rest {
            let s = line
                .strip_prefix("signature: ")
                .ok_or_else(|| bad("unexpected line"))?;
            signatures.push(s.to_string());
        }
        let info = Info {
            path,
            derivation,
            output,
            content_hash,
            references,
            compression,
            archive_size,
            parts,
            signatures,
        };
        // Re-serialise: the document must be in canonical form.
        if info.to_text()? != text {
            return Err(bad("not in canonical form"));
        }
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Info {
        Info {
            path: "/ruix/store/abc-hello-out".into(),
            derivation: "abc".into(),
            output: "out".into(),
            content_hash: "a".repeat(64),
            references: vec!["/ruix/store/def-musl-out".into()],
            compression: "zstd".into(),
            archive_size: 30,
            parts: vec![
                Part {
                    sha256: "b".repeat(64),
                    size: 10,
                },
                Part {
                    sha256: "c".repeat(64),
                    size: 20,
                },
            ],
            signatures: vec![],
        }
    }

    #[test]
    fn signed_documents_round_trip_and_verify() {
        let key = SecretKey::generate("ci").unwrap();
        let mut info = sample();
        info.sign(&key).unwrap();
        let text = info.to_text().unwrap();
        let parsed = Info::parse(&text).unwrap();
        assert_eq!(parsed, info);
        parsed.verify(&[key.public()]).unwrap();
    }

    #[test]
    fn unsigned_wrongly_signed_or_altered_documents_are_untrusted() {
        let key = SecretKey::generate("ci").unwrap();
        let other = SecretKey::generate("ci").unwrap();
        let unsigned = sample();
        assert!(matches!(
            unsigned.verify(&[key.public()]),
            Err(Error::Untrusted)
        ));
        let mut info = sample();
        info.sign(&other).unwrap();
        assert!(matches!(
            info.verify(&[key.public()]),
            Err(Error::Untrusted)
        ));
        let mut info = sample();
        info.sign(&key).unwrap();
        let altered = info
            .to_text()
            .unwrap()
            .replace(&"a".repeat(64), &"d".repeat(64));
        let parsed = Info::parse(&altered).unwrap();
        assert!(matches!(
            parsed.verify(&[key.public()]),
            Err(Error::Untrusted)
        ));
    }

    #[test]
    fn non_canonical_or_malformed_documents_are_refused() {
        let text = sample().to_text().unwrap();
        assert!(Info::parse(&text.replace("output: out\n", "")).is_err());
        assert!(Info::parse(&text.replace("path: ", "path:  ")).is_err());
        assert!(Info::parse(text.trim_end()).is_err());
        assert!(Info::parse(&format!("{text}extra: x\n")).is_err());
        let mut unsorted = sample();
        unsorted.references = vec!["/ruix/store/z".into(), "/ruix/store/a".into()];
        assert!(unsorted.to_text().is_err());
        let mut sizes = sample();
        sizes.archive_size = 31;
        assert!(sizes.to_text().is_err());
        let mut outside = sample();
        outside.path = "/etc/passwd".into();
        assert!(outside.to_text().is_err());
    }
}

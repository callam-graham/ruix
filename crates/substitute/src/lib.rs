//! Signed substitutes: store outputs built elsewhere, downloaded instead of
//! built (Phase 8 of the roadmap, `docs/roadmap-after-phase7.md`).
//!
//! An output travels as its canonical tree stream (`archive`), the same
//! bytes whose SHA-256 is the store's content hash, compressed with zstd
//! and split into parts (`pack`). A signed info document (`info`, `keys`)
//! names the output, its content hash, references and parts. A client
//! accepts an output only if an authorised key signed its info document,
//! every part has its recorded hash, and the unpacked tree has the signed
//! content hash.

pub mod archive;
pub mod info;
pub mod keys;
pub mod pack;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("invalid archive: {0}")]
    Archive(String),
    #[error("invalid info document: {0}")]
    Info(String),
    #[error("invalid key: {0}")]
    Key(String),
    #[error("no valid signature from a trusted key")]
    Untrusted,
    #[error("hash mismatch for {what}: expected {expected}, got {actual}")]
    HashMismatch {
        what: String,
        expected: String,
        actual: String,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

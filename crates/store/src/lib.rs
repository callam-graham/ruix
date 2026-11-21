//! Local backing store and verified single-file seed imports.
use fs2::FileExt;
use ruix_common::Input;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use thiserror::Error;
mod build;
mod source;
pub use build::{BuildReport, OutputMetadata};
pub use ruix_source::{ArchiveFormat, unpack_archive};

#[derive(Debug, Error)]
pub enum Error {
    #[error("store I/O: {0}")]
    Io(#[from] io::Error),
    #[error("store database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("invalid store reference: {0}")]
    Contract(#[from] ruix_common::Error),
    #[error("seed hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("source: {0}")]
    Source(String),
    #[error("build: {0}")]
    Build(String),
    #[error("invalid seed: {0}")]
    InvalidSeed(String),
}
pub type Result<T> = std::result::Result<T, Error>;
pub struct Store {
    root: PathBuf,
    db: Connection,
    _lock: File,
}
impl Store {
    /// The backing directory is private to this store; logical paths stay /ruix/store.
    /// An exclusive process lock serializes import and (eventually) builds.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(path.as_ref())?;
        let root = fs::canonicalize(path)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("lock"))?;
        lock.lock_exclusive()?;
        let marker = root.join(".ruix-store-v1");
        if !marker.exists() {
            for entry in fs::read_dir(&root)? {
                if entry?.file_name() != "lock" {
                    return Err(Error::Build(
                        "refusing to initialize a nonempty directory".into(),
                    ));
                }
            }
            fs::write(&marker, b"ruix-store-v1\n")?;
            File::open(&marker)?.sync_all()?;
            File::open(&root)?.sync_all()?;
        } else if fs::read(&marker)? != b"ruix-store-v1\n" {
            return Err(Error::Build("invalid store marker".into()));
        }
        fs::create_dir_all(root.join("store"))?;
        fs::create_dir_all(root.join("staging"))?;
        let db = Connection::open(root.join("metadata.sqlite"))?;
        db.execute_batch("PRAGMA foreign_keys = ON; CREATE TABLE IF NOT EXISTS seeds (path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, name TEXT NOT NULL);")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS outputs (derivation TEXT NOT NULL, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, hash TEXT NOT NULL, refs TEXT NOT NULL, PRIMARY KEY(derivation,name));")?;
        let store = Self {
            root,
            db,
            _lock: lock,
        };
        store.recover()?;
        Ok(store)
    }
    pub fn backing_path(&self, logical: &str) -> Result<PathBuf> {
        let component = logical
            .strip_prefix("/ruix/store/")
            .ok_or_else(|| Error::InvalidSeed("path is outside logical store".into()))?;
        if component.is_empty() || component.contains('/') || component == "." || component == ".."
        {
            return Err(Error::InvalidSeed("invalid store path".into()));
        }
        Ok(self.root.join("store").join(component))
    }
    /// Copy and verify bytes before publishing. A failed verification never registers a seed.
    pub fn import_seed(
        &mut self,
        source: impl AsRef<Path>,
        expected: &str,
        name: &str,
    ) -> Result<String> {
        validate_seed_fields(expected, name)?;
        let seed = Input::Seed {
            sha256: expected.into(),
            name: name.into(),
        };
        let logical = seed.seed_path()?;
        let target = self.backing_path(&logical)?;
        let mut src = File::open(source)?;
        if !src.metadata()?.is_file() {
            return Err(Error::InvalidSeed("seed must be a regular file".into()));
        }
        let mut temp = tempfile::NamedTempFile::new_in(self.root.join("staging"))?;
        let mut hash = Sha256::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            temp.write_all(&buf[..n])?;
        }
        let actual = format!("{:x}", hash.finalize());
        if expected != actual {
            return Err(Error::HashMismatch {
                expected: expected.into(),
                actual,
            });
        }
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o555))?;
        temp.as_file().sync_all()?;
        if target.exists() {
            let actual = hash_file(&target)?;
            if actual != expected {
                return Err(Error::HashMismatch {
                    expected: expected.into(),
                    actual,
                });
            }
        } else {
            temp.persist_noclobber(&target).map_err(|e| e.error)?;
            File::open(self.root.join("store"))?.sync_all()?;
        }
        self.db.execute(
            "INSERT OR IGNORE INTO seeds(path,sha256,name) VALUES (?1,?2,?3)",
            params![logical, expected, name],
        )?;
        Ok(logical)
    }
    pub fn verify_seed(&self, seed: &Input) -> Result<PathBuf> {
        let (expected, name) = match seed {
            Input::Seed { sha256, name } => (sha256, name),
            Input::SeedTree { .. } => {
                return Err(Error::InvalidSeed(
                    "tree seed registration is not implemented".into(),
                ));
            }
            _ => return Err(Error::InvalidSeed("expected seed reference".into())),
        };
        let logical = seed.seed_path()?;
        let registered: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM seeds WHERE path=?1 AND sha256=?2 AND name=?3)",
            params![logical, expected, name],
            |r| r.get(0),
        )?;
        if !registered {
            return Err(Error::InvalidSeed(format!("unregistered seed {logical}")));
        }
        let path = self.backing_path(&logical)?;
        if fs::symlink_metadata(&path)?.permissions().mode() & 0o222 != 0 {
            return Err(Error::InvalidSeed(format!(
                "registered seed is writable: {logical}"
            )));
        }
        let actual = hash_file(&path)?;
        if &actual != expected {
            return Err(Error::HashMismatch {
                expected: expected.clone(),
                actual,
            });
        }
        Ok(path)
    }
}
fn validate_seed_fields(expected: &str, name: &str) -> Result<()> {
    if expected.len() != 64
        || !expected
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || name.is_empty()
        || name.len() > 80
        || !name.as_bytes()[0].is_ascii_alphanumeric()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
    {
        return Err(Error::InvalidSeed("invalid digest or name".into()));
    }
    Ok(())
}
fn hash_file(path: &Path) -> Result<String> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(Error::InvalidSeed(
            "store object must be a regular file".into(),
        ));
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seed_import_verifies_and_reuses_bytes() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("seed");
        fs::write(&source, b"fixture").unwrap();
        let digest = ruix_common::sha256(b"fixture");
        let mut store = Store::open(t.path().join("backing")).unwrap();
        assert!(matches!(
            store.import_seed(&source, &"0".repeat(64), "seed"),
            Err(Error::HashMismatch { .. })
        ));
        let seed = Input::Seed {
            sha256: digest.clone(),
            name: "seed".into(),
        };
        assert!(store.verify_seed(&seed).is_err());
        let path = store.import_seed(&source, &digest, "seed").unwrap();
        assert_eq!(path, store.import_seed(&source, &digest, "seed").unwrap());
        assert_eq!(
            fs::read(store.verify_seed(&seed).unwrap()).unwrap(),
            b"fixture"
        );
        assert_eq!(
            fs::metadata(store.backing_path(&path).unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o555
        );
        assert!(store.backing_path("/ruix/store/../escape").is_err());
    }
}

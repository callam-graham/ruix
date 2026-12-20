//! Local backing store and verified single-file seed imports.
use fs2::FileExt;
use ruix_common::Input;
use ruix_common::SystemManifest;
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use thiserror::Error;
mod build;
mod check;
mod gc;
mod graft;
mod inventory;
mod source;
mod substitute;
mod transfer;
mod verify;
pub use build::{BuildReport, BuildSettings, OutputMetadata, mirror_url};
pub use check::Mismatch;
pub use gc::{GcOptions, GcRoot};
pub use inventory::{
    OriginKind, Provenance, SeedContent, SeedOrigin, SeedRecord, classify_origin,
    normalize_host_path,
};
pub use ruix_source::{ArchiveFormat, unpack_archive};
pub use substitute::Substituter;
pub use verify::{Repair, VerifyReport};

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
    /// A download failure worth retrying: no connection, a timeout, an
    /// interrupted body, or an HTTP 408, 429 or 5xx response.
    #[error("source: {0}")]
    SourceTransient(String),
    #[error("build: {0}")]
    Build(String),
    #[error("invalid seed: {0}")]
    InvalidSeed(String),
    #[error("store was opened read-only")]
    ReadOnly,
    #[error("build cancelled")]
    Cancelled,
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    /// Whether retrying the same operation later may succeed.
    pub fn is_transient(&self) -> bool {
        matches!(self, Error::SourceTransient(_))
    }
}
pub struct Store {
    root: PathBuf,
    db: Connection,
    /// Exclusive process lock; absent for read-only inspection handles.
    _lock: Option<File>,
    read_only: bool,
    settings: build::BuildSettings,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS seeds (path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS seed_origins (path TEXT NOT NULL REFERENCES seeds(path), kind TEXT NOT NULL, location TEXT NOT NULL, content TEXT NOT NULL DEFAULT 'unknown', PRIMARY KEY(path,kind,location));
CREATE TABLE IF NOT EXISTS outputs (derivation TEXT NOT NULL, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, hash TEXT NOT NULL, refs TEXT NOT NULL, PRIMARY KEY(derivation,name));
CREATE TABLE IF NOT EXISTS generations (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL, provenance TEXT NOT NULL, refs TEXT);
CREATE TABLE IF NOT EXISTS grafts (path TEXT PRIMARY KEY, original TEXT NOT NULL, replacements TEXT NOT NULL);
";

impl Store {
    /// The backing directory is private to this store; logical paths stay /ruix/store.
    /// An exclusive process lock serializes imports, builds and collection.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(path.as_ref())?;
        let root = fs::canonicalize(path)?;
        check_writer(
            unsafe { libc::geteuid() },
            std::os::unix::fs::MetadataExt::uid(&fs::metadata(&root)?),
            &root,
        )?;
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
        db.execute_batch("PRAGMA foreign_keys = ON;")?;
        db.execute_batch(SCHEMA)?;
        let store = Self {
            root,
            db,
            _lock: Some(lock),
            read_only: false,
            settings: Default::default(),
        };
        // Additive migrations for stores created by earlier versions.
        if !store.has_column("seed_origins", "content")? {
            store.db.execute_batch(
                "ALTER TABLE seed_origins ADD COLUMN content TEXT NOT NULL DEFAULT 'unknown';",
            )?;
        }
        if !store.has_column("generations", "refs")? {
            store
                .db
                .execute_batch("ALTER TABLE generations ADD COLUMN refs TEXT;")?;
        }
        store.recover()?;
        Ok(store)
    }

    /// Open an existing store for inspection only. Nothing is created,
    /// migrated or recovered, and no store lock is taken, so this works while
    /// another process holds the exclusive lock during a long build. The
    /// database is opened read-only; a store without a database (or without
    /// some tables) reads as empty. Mutating operations return
    /// [`Error::ReadOnly`].
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let root = fs::canonicalize(path.as_ref())?;
        let marker = root.join(".ruix-store-v1");
        match fs::read(&marker) {
            Ok(bytes) if bytes == b"ruix-store-v1\n" => {}
            Ok(_) => return Err(Error::Build("invalid store marker".into())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(Error::Build(format!(
                    "{} is not a ruix store",
                    root.display()
                )));
            }
            Err(e) => return Err(e.into()),
        }
        let database = root.join("metadata.sqlite");
        let db = if database.is_file() {
            Connection::open_with_flags(
                &database,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?
        } else {
            Connection::open_in_memory()?
        };
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(Self {
            root,
            db,
            _lock: None,
            read_only: true,
            settings: Default::default(),
        })
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
    pub(crate) fn writable(&self) -> Result<()> {
        if self.read_only {
            Err(Error::ReadOnly)
        } else {
            Ok(())
        }
    }
    pub(crate) fn has_table(&self, table: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            params![table],
            |r| r.get(0),
        )?)
    }
    pub(crate) fn has_column(&self, table: &str, column: &str) -> Result<bool> {
        if !self.has_table(table)? {
            return Ok(false);
        }
        let mut stmt = self.db.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(names.iter().any(|n| n == column))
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
    /// The lexically normalized absolute host path is recorded as the seed's
    /// origin, plus the canonical (symlink-resolved) path when it differs.
    pub fn import_seed(
        &mut self,
        source: impl AsRef<Path>,
        expected: &str,
        name: &str,
    ) -> Result<String> {
        self.import_seed_with(source, expected, name, SeedContent::Unknown)
    }

    /// [`Store::import_seed`] with a declared content kind for the bytes.
    pub fn import_seed_with(
        &mut self,
        source: impl AsRef<Path>,
        expected: &str,
        name: &str,
        content: SeedContent,
    ) -> Result<String> {
        let normalized = normalize_host_path(source.as_ref())?;
        let mut origins = vec![SeedOrigin {
            kind: OriginKind::HostPath,
            location: normalized.to_string_lossy().into_owned(),
            content,
        }];
        if let Ok(canonical) = fs::canonicalize(source.as_ref())
            && canonical != normalized
        {
            origins.push(SeedOrigin {
                kind: OriginKind::HostPath,
                location: canonical.to_string_lossy().into_owned(),
                content,
            });
        }
        self.import_seed_from(source.as_ref(), expected, name, &origins)
    }
    pub(crate) fn import_seed_from(
        &mut self,
        source: &Path,
        expected: &str,
        name: &str,
        origins: &[SeedOrigin],
    ) -> Result<String> {
        self.writable()?;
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
        if fs::symlink_metadata(&target).is_ok() {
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
        // The seed row and its origins commit together, so a crash cannot
        // leave a registered seed without the origin of this import.
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO seeds(path,sha256,name) VALUES (?1,?2,?3)",
            params![logical, expected, name],
        )?;
        for origin in origins {
            inventory::record_seed_origin(&tx, &logical, origin)?;
        }
        tx.commit()?;
        Ok(logical)
    }
    pub fn verify_seed(&self, seed: &Input) -> Result<PathBuf> {
        let (expected, name, tree) = match seed {
            Input::Seed { sha256, name } => (sha256, name, false),
            Input::SeedTree { sha256, name } => (sha256, name, true),
            _ => return Err(Error::InvalidSeed("expected seed reference".into())),
        };
        let logical = seed.seed_path()?;
        let registered: bool = self.has_table("seeds")?
            && self.db.query_row(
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
        let actual = if tree {
            if !fs::symlink_metadata(&path)?.is_dir() {
                return Err(Error::InvalidSeed(format!(
                    "tree seed is not a directory: {logical}"
                )));
            }
            build::content_hash(&path)?
        } else {
            hash_file(&path)?
        };
        if &actual != expected {
            return Err(Error::HashMismatch {
                expected: expected.clone(),
                actual,
            });
        }
        Ok(path)
    }

    /// Store a content-addressed system generation and root it against future GC.
    pub fn create_generation(&mut self, manifest: &SystemManifest) -> Result<Generation> {
        let roots = manifest
            .packages
            .iter()
            .map(|package| (package.clone(), package.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        self.create_generation_with_roots(manifest, &roots)
    }

    /// Store a generation with the resolved runtime store paths for its package
    /// identifiers. These references are kept beside the immutable manifest
    /// and in the database, which GC cross-checks.
    ///
    /// The object is assembled in staging and renamed into the store; the
    /// database row and the GC-root link are committed together (the link is
    /// created inside the open transaction), so after a crash either both
    /// exist or `recover()` removes the leftovers.
    pub fn create_generation_with_roots(
        &mut self,
        manifest: &SystemManifest,
        package_roots: &std::collections::BTreeMap<String, String>,
    ) -> Result<Generation> {
        self.writable()?;
        manifest.validate().map_err(Error::Contract)?;
        if package_roots
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            != manifest.packages
        {
            return Err(Error::Build(
                "generation store roots must resolve every manifest package exactly once".into(),
            ));
        }
        let references: Vec<_> = package_roots.values().cloned().collect();
        self.closure(&references)?;
        let bytes = manifest.canonical_bytes().map_err(Error::Contract)?;
        let id = manifest.id().map_err(Error::Contract)?;
        let name = format!("{}-generation", manifest.name);
        let path = format!("/ruix/store/{}-{name}", &id[..20]);
        let backing = self.backing_path(&path)?;
        let encoded_refs = serde_json::to_vec(&references)
            .map_err(|e| Error::Build(format!("encode generation roots: {e}")))?;
        if fs::symlink_metadata(&backing).is_err() {
            let staged = tempfile::Builder::new()
                .prefix("generation-")
                .tempdir_in(self.root.join("staging"))?;
            let object = staged.path().join("object");
            fs::create_dir(&object)?;
            for (file, contents) in [
                ("manifest.json", &bytes),
                ("references.json", &encoded_refs),
            ] {
                let target = object.join(file);
                fs::write(&target, contents)?;
                fs::set_permissions(&target, fs::Permissions::from_mode(0o444))?;
                File::open(&target)?.sync_all()?;
            }
            File::open(&object)?.sync_all()?;
            fs::rename(&object, &backing)?;
            fs::set_permissions(&backing, fs::Permissions::from_mode(0o555))?;
            File::open(&backing)?.sync_all()?;
            File::open(self.root.join("store"))?.sync_all()?;
        } else {
            let existing_refs: Vec<String> =
                serde_json::from_slice(&fs::read(backing.join("references.json"))?)
                    .map_err(|e| Error::Build(format!("invalid generation references: {e}")))?;
            if fs::read(backing.join("manifest.json"))? != bytes || existing_refs != references {
                return Err(Error::Build("generation identity collision".into()));
            }
        }
        let provenance =
            serde_json::to_string(&manifest.provenance).map_err(|e| Error::Build(e.to_string()))?;
        let created_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| Error::Build(e.to_string()))?
            .as_secs()
            .to_string();
        let refs_text = String::from_utf8(encoded_refs).map_err(|e| Error::Build(e.to_string()))?;
        let roots = self.root.join("gc-roots");
        fs::create_dir_all(&roots)?;
        let root = roots.join(&id);
        let tx = self.db.transaction()?;
        tx.execute("INSERT OR IGNORE INTO generations(id,name,path,created_at,provenance,refs) VALUES (?1,?2,?3,?4,?5,?6)", params![id, name, path, created_at, provenance, refs_text])?;
        // Fill in references for a row recorded by an older ruix.
        tx.execute(
            "UPDATE generations SET refs=?2 WHERE id=?1 AND refs IS NULL",
            params![id, refs_text],
        )?;
        match fs::symlink_metadata(&root) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if fs::read_link(&root)? != backing {
                    replace_symlink(&backing, &root)?;
                }
            }
            Ok(_) => {
                return Err(Error::Build(format!(
                    "generation root {id} is not a symlink"
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                create_symlink(&backing, &root)?;
                File::open(&roots)?.sync_all()?;
            }
            Err(e) => return Err(e.into()),
        }
        tx.commit()?;
        Ok(Generation { id, name, path })
    }

    pub fn generations(&self) -> Result<Vec<Generation>> {
        if !self.has_table("generations")? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .db
            .prepare("SELECT id,name,path FROM generations ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Generation {
                id: r.get(0)?,
                name: r.get(1)?,
                path: r.get(2)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::Database)
    }

    /// Retained (rooted) generations in the order they were created
    /// (numbered from 1 in that order), with their creation times (Unix
    /// seconds). An unrooted generation stays registered until GC.
    /// Every registered output's logical path, in path order (`ruix
    /// publish --all`).
    pub fn output_paths(&self) -> Result<Vec<String>> {
        if !self.has_table("outputs")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.db.prepare("SELECT path FROM outputs ORDER BY path")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::Database)
    }

    pub fn generations_in_order(&self) -> Result<Vec<(Generation, String)>> {
        if !self.has_table("generations")? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .db
            .prepare("SELECT id,name,path,created_at FROM generations ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                Generation {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    path: r.get(2)?,
                },
                r.get::<_, String>(3)?,
            ))
        })?;
        let all = rows
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::Database)?;
        let roots = self.root.join("gc-roots");
        Ok(all
            .into_iter()
            .filter(|(g, _)| fs::symlink_metadata(roots.join(&g.id)).is_ok())
            .collect())
    }

    /// Stop retaining a generation. Its objects are removed by the next GC pass.
    pub fn unroot_generation(&mut self, id: &str) -> Result<()> {
        self.writable()?;
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Build("invalid generation id".into()));
        }
        let known: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM generations WHERE id=?1)",
            params![id],
            |row| row.get(0),
        )?;
        if !known {
            return Err(Error::Build("unknown generation".into()));
        }
        let root = self.root.join("gc-roots").join(id);
        match fs::symlink_metadata(&root) {
            Ok(meta) if meta.file_type().is_symlink() => fs::remove_file(root)?,
            Ok(_) => return Err(Error::Build("generation root is not a symlink".into())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        File::open(self.root.join("gc-roots"))?.sync_all()?;
        Ok(())
    }

    /// Atomically replace profile symlink; /run/current-system resolves through
    /// the stable profile link. A preparation error leaves the selected profile intact.
    pub fn select_generation(
        &self,
        generation_id: &str,
        test_root: impl AsRef<Path>,
    ) -> Result<()> {
        self.select_generation_with(generation_id, test_root, || Ok(()))
    }

    pub fn select_generation_with<F>(
        &self,
        generation_id: &str,
        test_root: impl AsRef<Path>,
        prepare: F,
    ) -> Result<()>
    where
        F: FnOnce() -> Result<()>,
    {
        let generation = self
            .generations()?
            .into_iter()
            .find(|g| g.id == generation_id)
            .ok_or_else(|| Error::Build("unknown generation".into()))?;
        let object = self.backing_path(&generation.path)?;
        if !object.is_dir() {
            return Err(Error::Build("generation object is missing".into()));
        }
        prepare()?;
        let root = test_root.as_ref();
        fs::create_dir_all(root.join("run"))?;
        let profile = root.join("profile");
        let run_link = root.join("run/current-system");
        replace_symlink(&object, &profile)?;
        let wanted = Path::new("../profile");
        match fs::symlink_metadata(&run_link) {
            // A dangling or stale link is replaced atomically.
            Ok(meta) if meta.file_type().is_symlink() => {
                if fs::read_link(&run_link)? != wanted {
                    replace_symlink(wanted, &run_link)?;
                }
            }
            Ok(_) => {
                return Err(Error::Build(format!(
                    "{} exists and is not a symlink",
                    run_link.display()
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => create_symlink(wanted, &run_link)?,
            Err(e) => return Err(e.into()),
        }
        File::open(root)?.sync_all()?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generation {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// An HTTP client builder whose TLS uses aws-lc-rs, preferring the hybrid
/// post-quantum key exchange X25519MLKEM768 (falling back to X25519 when
/// the server does not offer it). Every ruix HTTP client is made here.
pub fn http_client_builder() -> reqwest::blocking::ClientBuilder {
    static PROVIDER: std::sync::Once = std::sync::Once::new();
    PROVIDER.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    // A generic client name: some sites (sourcehut) refuse requests
    // without a User-Agent.
    reqwest::blocking::Client::builder().user_agent(concat!("ruix/", env!("CARGO_PKG_VERSION")))
}

/// Root may not write a store another account owns: the files it created
/// would be root's, and the owner (the daemon's account) could no longer
/// collect them. Such a store is changed through its daemon instead.
fn check_writer(euid: u32, owner: u32, root: &Path) -> Result<()> {
    if euid == 0 && owner != 0 {
        return Err(Error::Build(format!(
            "{} is owned by uid {owner}: as root, change it through its daemon (`ruix daemon`), not directly",
            root.display()
        )));
    }
    Ok(())
}

fn create_symlink(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}
/// Replace `link` atomically with a symlink to `target` (temporary link plus rename).
fn replace_symlink(target: &Path, link: &Path) -> Result<()> {
    let parent = link
        .parent()
        .ok_or_else(|| Error::Build("link has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let file_name = link
        .file_name()
        .ok_or_else(|| Error::Build("link has no name".into()))?
        .to_string_lossy();
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    create_symlink(target, &tmp)?;
    fs::rename(&tmp, link)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}
pub(crate) fn validate_seed_fields(expected: &str, name: &str) -> Result<()> {
    if expected.len() != 64
        || !expected
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || !valid_name(name)
    {
        return Err(Error::InvalidSeed("invalid digest or name".into()));
    }
    Ok(())
}
/// Store object and root names: 1-80 bytes of `[A-Za-z0-9+_.-]`, starting
/// alphanumeric.
pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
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
mod writer_tests {
    #[test]
    fn root_may_not_write_another_accounts_store() {
        let p = std::path::Path::new("/ruix");
        assert!(super::check_writer(0, 980, p).is_err());
        assert!(super::check_writer(0, 0, p).is_ok());
        assert!(super::check_writer(1000, 1000, p).is_ok());
        // Other mismatches fail later on permissions, as before.
        assert!(super::check_writer(1000, 980, p).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruix_common::{AccountSpec, ServiceSpec};
    use std::collections::{BTreeMap, BTreeSet};
    fn manifest(label: &str) -> SystemManifest {
        SystemManifest {
            ir_version: 1,
            name: "test-system".into(),
            packages: BTreeSet::new(),
            accounts: BTreeMap::<String, AccountSpec>::new(),
            static_files: BTreeMap::new(),
            activation: vec![],
            services: BTreeMap::<String, ServiceSpec>::new(),
            provenance: BTreeMap::from([("revision".into(), label.into())]),
            ..Default::default()
        }
    }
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
    #[test]
    fn seed_imports_record_origins_and_failed_imports_record_none() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("helper");
        fs::write(&source, b"helper bytes").unwrap();
        let digest = ruix_common::sha256(b"helper bytes");
        let mut store = Store::open(t.path().join("backing")).unwrap();
        assert!(
            store
                .import_seed(&source, &"0".repeat(64), "helper")
                .is_err()
        );
        assert!(store.seed_records().unwrap().is_empty());
        let logical = store.import_seed(&source, &digest, "helper").unwrap();
        // Re-import is idempotent and does not duplicate the origin.
        store.import_seed(&source, &digest, "helper").unwrap();
        let record = store.seed_record(&logical).unwrap().unwrap();
        assert_eq!(record.sha256, digest);
        assert_eq!(
            record.origins,
            vec![SeedOrigin::new(
                OriginKind::HostPath,
                fs::canonicalize(&source).unwrap().to_string_lossy()
            )]
        );
        assert_eq!(record.provenance(), Provenance::LocalFile);
        // A pinned fetch of the same bytes outranks the host copy.
        store
            .record_seed_origin(
                &logical,
                &SeedOrigin::new(OriginKind::Fetched, "https://example.invalid/helper"),
            )
            .unwrap();
        let record = store.seed_record(&logical).unwrap().unwrap();
        assert_eq!(record.origins.len(), 2);
        assert_eq!(record.provenance(), Provenance::Fetched);
        assert_eq!(store.seed_records().unwrap(), vec![record]);
        assert!(store.seed_record("/ruix/store/absent").unwrap().is_none());
        for (location, expected) in [
            ("/usr/bin/make", Provenance::HostSystem),
            ("/lib64/ld-linux-x86-64.so.2", Provenance::HostSystem),
            ("/usr/lib/x86_64-linux-gnu/crt1.o", Provenance::HostSystem),
            (
                "/home/u/ruix/target/release/ruix-linux-build",
                Provenance::LocalFile,
            ),
            ("/usrlocal/thing", Provenance::LocalFile),
            ("/usr/../home/u/evil", Provenance::LocalFile),
            ("/home/u/../../usr/bin/make", Provenance::HostSystem),
            ("relative/usr/bin/make", Provenance::LocalFile),
        ] {
            let origin = SeedOrigin::new(OriginKind::HostPath, location);
            assert_eq!(classify_origin(&origin), expected, "{location}");
        }
        let legacy = SeedRecord {
            path: "/ruix/store/x-legacy".into(),
            sha256: digest,
            name: "legacy".into(),
            origins: vec![],
        };
        assert_eq!(legacy.provenance(), Provenance::Unrecorded);
    }
    #[test]
    fn generations_are_retained_rooted_and_selected_atomically() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let first = store.create_generation(&manifest("pkg-a")).unwrap();
        let second = store.create_generation(&manifest("pkg-b")).unwrap();
        assert_eq!(store.generations().unwrap().len(), 2);
        assert!(
            t.path()
                .join("backing/gc-roots")
                .join(&first.id)
                .is_symlink()
        );
        let test_root = t.path().join("system");
        store.select_generation(&first.id, &test_root).unwrap();
        assert!(fs::read_link(test_root.join("run/current-system")).is_ok());
        let selected = fs::canonicalize(test_root.join("profile")).unwrap();
        assert_eq!(selected, store.backing_path(&first.path).unwrap());
        assert!(
            store
                .select_generation_with(&second.id, &test_root, || Err(Error::Build(
                    "injected activation failure".into()
                )))
                .is_err()
        );
        assert_eq!(
            fs::canonicalize(test_root.join("profile")).unwrap(),
            selected
        );
        store.select_generation(&second.id, &test_root).unwrap();
        assert_eq!(
            fs::canonicalize(test_root.join("run/current-system")).unwrap(),
            store.backing_path(&second.path).unwrap()
        );
        assert_eq!(store.generations().unwrap().len(), 2);
    }

    #[test]
    fn gc_keeps_both_generation_closures_and_collects_unrooted_objects() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let publish = |store: &mut Store, key: &str, bytes: &[u8], refs: &[String]| {
            let logical = format!("/ruix/store/{key}");
            let path = store.backing_path(&logical).unwrap();
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o555)).unwrap();
            let digest = build::content_hash(&path).unwrap();
            store.db.execute("INSERT INTO outputs(derivation,name,path,hash,refs) VALUES (?1,'out',?2,?3,?4)", params![key, logical, digest, serde_json::to_string(refs).unwrap()]).unwrap();
            logical
        };
        let a = publish(&mut store, "a-object", b"generation a", &[]);
        let b = publish(&mut store, "b-object", b"generation b", &[]);
        let junk = publish(&mut store, "unreferenced", b"junk", &[]);
        let mut first_manifest = manifest(&a);
        first_manifest.packages = BTreeSet::from(["pkg-a".into()]);
        let mut second_manifest = manifest(&b);
        second_manifest.packages = BTreeSet::from(["pkg-b".into()]);
        assert!(store.create_generation(&first_manifest).is_err());
        let first = store
            .create_generation_with_roots(
                &first_manifest,
                &std::collections::BTreeMap::from([("pkg-a".into(), a.clone())]),
            )
            .unwrap();
        let second = store
            .create_generation_with_roots(
                &second_manifest,
                &std::collections::BTreeMap::from([("pkg-b".into(), b.clone())]),
            )
            .unwrap();
        assert_eq!(store.generations().unwrap().len(), 2);
        assert_eq!(store.gc().unwrap(), vec![junk.clone()]);
        assert!(store.backing_path(&a).unwrap().exists());
        assert!(store.backing_path(&b).unwrap().exists());
        store.unroot_generation(&second.id).unwrap();
        assert_eq!(store.gc().unwrap(), vec![b.clone(), second.path.clone()]);
        assert!(store.backing_path(&a).unwrap().exists());
        assert!(!store.backing_path(&b).unwrap().exists());
        assert!(store.backing_path(&first.path).unwrap().exists());
        assert!(!store.backing_path(&second.path).unwrap().exists());
        assert_eq!(store.generations().unwrap(), vec![first]);
    }
    #[test]
    fn reopening_the_store_keeps_generation_backings() {
        let t = tempfile::tempdir().unwrap();
        let store_path = t.path().join("store");
        let mut store = Store::open(&store_path)
            .map_err(|e| format!("open1: {e:?}"))
            .unwrap();
        let first = store
            .create_generation(&manifest("persist"))
            .map_err(|e| format!("create: {e:?}"))
            .unwrap();
        // Reopening runs recover(); generation backings must survive it even
        // though they are registered only in the generations table.
        drop(store);
        let store = Store::open(&store_path)
            .map_err(|e| format!("open2: {e:?}"))
            .unwrap();
        assert!(
            store.backing_path(&first.path).unwrap().exists(),
            "recover() deleted a generation backing directory"
        );
    }

    fn publish_file(store: &mut Store, key: &str, bytes: &[u8], refs: &[String]) -> String {
        let logical = format!("/ruix/store/{key}");
        let path = store.backing_path(&logical).unwrap();
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        register(store, key, &logical, refs)
    }
    fn register(store: &mut Store, key: &str, logical: &str, refs: &[String]) -> String {
        let path = store.backing_path(logical).unwrap();
        let digest = build::content_hash(&path).unwrap();
        store
            .db
            .execute(
                "INSERT INTO outputs(derivation,name,path,hash,refs) VALUES (?1,'out',?2,?3,?4)",
                params![key, logical, digest, serde_json::to_string(refs).unwrap()],
            )
            .unwrap();
        logical.to_string()
    }
    /// A read-only directory output: 0555 directories, 0444 files.
    fn publish_tree(store: &mut Store, key: &str) -> String {
        let logical = format!("/ruix/store/{key}");
        let path = store.backing_path(&logical).unwrap();
        fs::create_dir_all(path.join("lib/nested")).unwrap();
        fs::write(path.join("lib/nested/file"), b"x").unwrap();
        std::os::unix::fs::symlink("nested/file", path.join("lib/link")).unwrap();
        fs::set_permissions(
            path.join("lib/nested/file"),
            fs::Permissions::from_mode(0o444),
        )
        .unwrap();
        for p in [path.join("lib/nested"), path.join("lib"), path.clone()] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o555)).unwrap();
        }
        register(store, key, &logical, &[])
    }

    #[test]
    fn gc_refuses_a_rootless_store_and_dry_run_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let object = publish_file(&mut store, "stage1", b"bootstrap stage", &[]);
        let err = store.gc().unwrap_err().to_string();
        assert!(err.contains("no generation or user roots"), "{err}");
        assert_eq!(store.gc_plan().unwrap(), vec![object.clone()]);
        assert_eq!(
            store
                .gc_with(GcOptions {
                    dry_run: true,
                    allow_no_roots: false
                })
                .unwrap(),
            vec![object.clone()]
        );
        assert!(store.backing_path(&object).unwrap().exists());
        assert!(store.output_metadata("stage1", "out").unwrap().is_some());
        assert_eq!(
            store
                .gc_with(GcOptions {
                    dry_run: false,
                    allow_no_roots: true
                })
                .unwrap(),
            vec![object.clone()]
        );
        assert!(!store.backing_path(&object).unwrap().exists());
    }

    #[test]
    fn gc_removes_read_only_directory_outputs_without_privileges() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let keep = publish_file(&mut store, "keep", b"kept", &[]);
        let tree = publish_tree(&mut store, "tree");
        store.add_root("keep", &keep).unwrap();
        assert_eq!(store.gc().unwrap(), vec![tree.clone()]);
        assert!(fs::symlink_metadata(store.backing_path(&tree).unwrap()).is_err());
        assert!(store.backing_path(&keep).unwrap().exists());
    }

    #[test]
    fn user_roots_retain_their_closure_until_removed() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let dep = publish_file(&mut store, "dep", b"dependency", &[]);
        let top = publish_file(&mut store, "top", b"top", std::slice::from_ref(&dep));
        let junk = publish_file(&mut store, "junk", b"junk", &[]);
        assert!(store.add_root("bad/name", &top).is_err());
        assert!(store.add_root("x", "/ruix/store/unregistered").is_err());
        let root = store.add_root("rust-stage1", &top).unwrap();
        assert_eq!(store.list_roots().unwrap(), vec![root.clone()]);
        // Replacing a root of the same name is atomic and idempotent.
        assert_eq!(store.add_root("rust-stage1", &top).unwrap(), root);
        assert_eq!(store.gc().unwrap(), vec![junk]);
        assert!(store.backing_path(&dep).unwrap().exists());
        store.remove_root("rust-stage1").unwrap();
        assert!(store.remove_root("rust-stage1").is_err());
        assert!(store.list_roots().unwrap().is_empty());
        assert!(store.gc().is_err(), "rootless store again");
        assert_eq!(
            store
                .gc_with(GcOptions {
                    dry_run: false,
                    allow_no_roots: true
                })
                .unwrap(),
            vec![dep, top]
        );
    }

    #[test]
    fn a_user_root_on_a_generation_retains_it() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let a = publish_file(&mut store, "a", b"a", &[]);
        let mut m = manifest("root-gen");
        m.packages = BTreeSet::from(["pkg".into()]);
        let generation = store
            .create_generation_with_roots(&m, &BTreeMap::from([("pkg".into(), a.clone())]))
            .unwrap();
        store.add_root("pinned", &generation.path).unwrap();
        store.unroot_generation(&generation.id).unwrap();
        assert!(store.gc().unwrap().is_empty());
        assert_eq!(store.generations().unwrap(), vec![generation.clone()]);
        // Generation objects are read-only and still collectable.
        store.remove_root("pinned").unwrap();
        assert_eq!(
            store
                .gc_with(GcOptions {
                    dry_run: false,
                    allow_no_roots: true
                })
                .unwrap(),
            vec![a, generation.path.clone()]
        );
        assert!(fs::symlink_metadata(store.backing_path(&generation.path).unwrap()).is_err());
    }

    #[test]
    fn interrupted_gc_leaves_only_unregistered_files_that_recover_removes() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("backing");
        let mut store = Store::open(&path).unwrap();
        let tree = publish_tree(&mut store, "tree");
        // GC committed the row deletion, then the process died mid-removal.
        store
            .db
            .execute("DELETE FROM outputs WHERE path=?1", params![tree])
            .unwrap();
        let backing = store.backing_path(&tree).unwrap();
        drop(store);
        assert!(backing.exists());
        let store = Store::open(&path).unwrap();
        assert!(fs::symlink_metadata(&backing).is_err());
        assert!(store.output_metadata("tree", "out").unwrap().is_none());
    }

    #[test]
    fn gc_rejects_tampered_generation_references() {
        let t = tempfile::tempdir().unwrap();
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let a = publish_file(&mut store, "a", b"a", &[]);
        let b = publish_file(&mut store, "b", b"b", &[]);
        let mut m = manifest("tamper");
        m.packages = BTreeSet::from(["pkg".into()]);
        let generation = store
            .create_generation_with_roots(&m, &BTreeMap::from([("pkg".into(), a.clone())]))
            .unwrap();
        let backing = store.backing_path(&generation.path).unwrap();
        assert_eq!(
            fs::metadata(backing.join("references.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o444
        );
        fs::set_permissions(&backing, fs::Permissions::from_mode(0o755)).unwrap();
        let refs = backing.join("references.json");
        fs::set_permissions(&refs, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(
            &refs,
            serde_json::to_vec(&vec![a.clone(), b.clone()]).unwrap(),
        )
        .unwrap();
        let err = store.gc().unwrap_err().to_string();
        assert!(
            err.contains("differs from the recorded references"),
            "{err}"
        );
        assert!(store.backing_path(&b).unwrap().exists());
    }

    #[test]
    fn recover_removes_roots_of_uncommitted_generations_and_select_replaces_stale_links() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("backing");
        let mut store = Store::open(&path).unwrap();
        let generation = store.create_generation(&manifest("kept")).unwrap();
        drop(store);
        // A crash after linking but before the generation row committed.
        let stray = path.join("gc-roots").join("abcdef");
        std::os::unix::fs::symlink(path.join("store/missing-generation"), &stray).unwrap();
        let store = Store::open(&path).unwrap();
        assert!(fs::symlink_metadata(&stray).is_err());
        assert!(path.join("gc-roots").join(&generation.id).is_symlink());
        // A dangling run/current-system link is replaced, not an EEXIST error.
        let root = t.path().join("system");
        fs::create_dir_all(root.join("run")).unwrap();
        std::os::unix::fs::symlink("/nonexistent", root.join("run/current-system")).unwrap();
        store.select_generation(&generation.id, &root).unwrap();
        assert_eq!(
            fs::read_link(root.join("run/current-system")).unwrap(),
            Path::new("../profile")
        );
    }

    #[test]
    fn host_paths_are_normalized_before_recording() {
        assert_eq!(
            normalize_host_path(Path::new("/usr/../home/x/./y")).unwrap(),
            Path::new("/home/x/y")
        );
        assert_eq!(
            normalize_host_path(Path::new("/../../etc")).unwrap(),
            Path::new("/etc")
        );
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("a/b");
        fs::create_dir_all(&dir).unwrap();
        fs::write(t.path().join("a/seed"), b"seed").unwrap();
        let digest = ruix_common::sha256(b"seed");
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let logical = store
            .import_seed(dir.join("../seed"), &digest, "seed")
            .unwrap();
        let record = store.seed_record(&logical).unwrap().unwrap();
        let canonical = fs::canonicalize(t.path().join("a/seed")).unwrap();
        assert!(
            record.origins.iter().all(|o| !o.location.contains("/../")),
            "{:?}",
            record.origins
        );
        assert!(
            record
                .origins
                .iter()
                .any(|o| Path::new(&o.location) == canonical)
        );
    }

    #[test]
    fn declared_content_is_recorded_and_conflicts_are_rejected() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("tarball");
        fs::write(&source, b"source archive").unwrap();
        let digest = ruix_common::sha256(b"source archive");
        let mut store = Store::open(t.path().join("backing")).unwrap();
        let logical = store
            .import_seed_with(&source, &digest, "src.tar", SeedContent::Source)
            .unwrap();
        // An undeclared re-import keeps the declaration.
        store.import_seed(&source, &digest, "src.tar").unwrap();
        let record = store.seed_record(&logical).unwrap().unwrap();
        assert_eq!(record.content(), SeedContent::Source);
        assert!(!record.is_fetched_source(), "host copy, not fetched");
        assert!(
            store
                .import_seed_with(&source, &digest, "src.tar", SeedContent::Binary)
                .is_err()
        );
        assert_eq!(
            store.seed_record(&logical).unwrap().unwrap().content(),
            SeedContent::Source
        );
    }

    #[test]
    fn read_only_open_creates_nothing_and_ignores_the_store_lock() {
        let t = tempfile::tempdir().unwrap();
        let missing = t.path().join("missing");
        assert!(Store::open_read_only(&missing).is_err());
        assert!(!missing.exists());
        let not_a_store = t.path().join("plain");
        fs::create_dir(&not_a_store).unwrap();
        assert!(Store::open_read_only(&not_a_store).is_err());
        assert_eq!(fs::read_dir(&not_a_store).unwrap().count(), 0);

        let path = t.path().join("backing");
        let source = t.path().join("seed");
        fs::write(&source, b"seed bytes").unwrap();
        let digest = ruix_common::sha256(b"seed bytes");
        let mut writer = Store::open(&path).unwrap();
        writer.import_seed(&source, &digest, "seed").unwrap();
        publish_file(&mut writer, "obj", b"obj", &[]);
        let listing = |p: &Path| {
            let mut names: Vec<_> = fs::read_dir(p)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = listing(&path);
        // The writer still holds the exclusive lock.
        let mut reader = Store::open_read_only(&path).unwrap();
        assert!(reader.is_read_only());
        assert_eq!(reader.seed_records().unwrap().len(), 1);
        assert_eq!(
            reader.gc_plan().unwrap(),
            vec!["/ruix/store/obj".to_string()]
        );
        assert!(matches!(
            reader.import_seed(&source, &digest, "other"),
            Err(Error::ReadOnly)
        ));
        assert!(matches!(
            reader.gc_with(GcOptions {
                dry_run: false,
                allow_no_roots: true
            }),
            Err(Error::ReadOnly)
        ));
        assert!(matches!(
            reader.add_root("x", "/ruix/store/obj"),
            Err(Error::ReadOnly)
        ));
        assert_eq!(listing(&path), before);
        drop(writer);

        // A store whose database predates every table reads as empty.
        let bare = t.path().join("bare");
        fs::create_dir(&bare).unwrap();
        fs::write(bare.join(".ruix-store-v1"), b"ruix-store-v1\n").unwrap();
        let reader = Store::open_read_only(&bare).unwrap();
        assert!(reader.seed_records().unwrap().is_empty());
        assert!(reader.generations().unwrap().is_empty());
        assert!(reader.gc_plan().unwrap().is_empty());
        assert_eq!(listing(&bare).len(), 1);
    }
}

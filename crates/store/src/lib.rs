//! Local backing store and verified single-file seed imports.
use fs2::FileExt;
use ruix_common::Input;
use ruix_common::SystemManifest;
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
mod inventory;
mod source;
pub use build::{BuildReport, OutputMetadata};
pub use inventory::{OriginKind, Provenance, SeedOrigin, SeedRecord, classify_origin};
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
        // Additive provenance table: stores created before it have seeds with
        // no recorded origin, which the inventory reports as unrecorded.
        db.execute_batch("CREATE TABLE IF NOT EXISTS seed_origins (path TEXT NOT NULL REFERENCES seeds(path), kind TEXT NOT NULL, location TEXT NOT NULL, PRIMARY KEY(path,kind,location));")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS outputs (derivation TEXT NOT NULL, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, hash TEXT NOT NULL, refs TEXT NOT NULL, PRIMARY KEY(derivation,name));")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS generations (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL, provenance TEXT NOT NULL);")?;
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
    /// The absolute (symlink-unresolved) host path is recorded as the seed's origin.
    pub fn import_seed(
        &mut self,
        source: impl AsRef<Path>,
        expected: &str,
        name: &str,
    ) -> Result<String> {
        let location = std::path::absolute(source.as_ref())?
            .to_string_lossy()
            .into_owned();
        self.import_seed_from(
            source.as_ref(),
            expected,
            name,
            &SeedOrigin {
                kind: OriginKind::HostPath,
                location,
            },
        )
    }
    pub(crate) fn import_seed_from(
        &mut self,
        source: &Path,
        expected: &str,
        name: &str,
        origin: &SeedOrigin,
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
        self.record_seed_origin(&logical, origin)?;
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
    /// identifiers. These references are kept beside the immutable manifest.
    pub fn create_generation_with_roots(
        &mut self,
        manifest: &SystemManifest,
        package_roots: &std::collections::BTreeMap<String, String>,
    ) -> Result<Generation> {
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
        if !backing.exists() {
            fs::create_dir(&backing)?;
            fs::write(backing.join("manifest.json"), &bytes)?;
            let roots = serde_json::to_vec(&references)
                .map_err(|e| Error::Build(format!("encode generation roots: {e}")))?;
            fs::write(backing.join("references.json"), roots)?;
            File::open(backing.join("manifest.json"))?.sync_all()?;
            File::open(backing.join("references.json"))?.sync_all()?;
            File::open(&backing)?.sync_all()?;
            File::open(backing.parent().unwrap())?.sync_all()?;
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
        self.db.execute("INSERT OR IGNORE INTO generations(id,name,path,created_at,provenance) VALUES (?1,?2,?3,?4,?5)", params![id, name, path, created_at, provenance])?;
        let roots = self.root.join("gc-roots");
        fs::create_dir_all(&roots)?;
        let root = roots.join(&id);
        if !root.exists() {
            create_symlink(&backing, &root)?;
            File::open(&roots)?.sync_all()?;
        }
        Ok(Generation { id, name, path })
    }

    pub fn generations(&self) -> Result<Vec<Generation>> {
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

    /// Stop retaining a generation. Its objects are removed by the next GC pass.
    pub fn unroot_generation(&mut self, id: &str) -> Result<()> {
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

    /// Collect published derivation outputs outside every retained generation
    /// closure. Generation roots are the symlinks created by create_generation.
    pub fn gc(&mut self) -> Result<Vec<String>> {
        let mut live = std::collections::BTreeSet::new();
        let mut rooted_generations = std::collections::BTreeSet::new();
        let roots = self.root.join("gc-roots");
        if roots.exists() {
            for entry in fs::read_dir(&roots)? {
                let entry = entry?;
                let id = entry.file_name().to_string_lossy().into_owned();
                if !entry.file_type()?.is_symlink() {
                    return Err(Error::Build(format!(
                        "generation root {id} is not a symlink"
                    )));
                }
                let generation_path = fs::canonicalize(entry.path())?;
                if !generation_path.starts_with(self.root.join("store")) {
                    return Err(Error::Build(format!(
                        "generation root {id} escapes the store"
                    )));
                }
                let manifest_bytes = fs::read(generation_path.join("manifest.json"))?;
                let manifest: SystemManifest =
                    serde_json::from_slice(&manifest_bytes).map_err(|e| {
                        Error::Build(format!("invalid rooted generation manifest: {e}"))
                    })?;
                manifest.validate()?;
                rooted_generations.insert(id);
                let references_path = generation_path.join("references.json");
                let references: Vec<String> = serde_json::from_slice(&fs::read(references_path)?)
                    .map_err(|e| {
                    Error::Build(format!("invalid rooted generation references: {e}"))
                })?;
                live.extend(references);
            }
        }
        let roots: Vec<_> = live.into_iter().collect();
        let reachable: std::collections::BTreeSet<_> = self.closure(&roots)?.into_iter().collect();
        let mut stmt = self.db.prepare("SELECT path FROM outputs ORDER BY path")?;
        let paths = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut collected = Vec::new();
        for logical in paths {
            if reachable.contains(&logical) {
                continue;
            }
            let path = self.backing_path(&logical)?;
            if path.is_dir() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
            self.db
                .execute("DELETE FROM outputs WHERE path=?1", params![logical])?;
            collected.push(logical);
        }
        let generations = self.generations()?;
        for generation in generations {
            if rooted_generations.contains(&generation.id) {
                continue;
            }
            let path = self.backing_path(&generation.path)?;
            if path.exists() {
                fs::remove_dir_all(path)?;
            }
            self.db.execute(
                "DELETE FROM generations WHERE id=?1",
                params![generation.id],
            )?;
            collected.push(generation.path);
        }
        if !collected.is_empty() {
            File::open(self.root.join("store"))?.sync_all()?;
        }
        Ok(collected)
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
        if !run_link.exists() {
            create_symlink(Path::new("../profile"), &run_link)?;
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

fn create_symlink(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}
fn replace_symlink(target: &Path, link: &Path) -> Result<()> {
    let parent = link
        .parent()
        .ok_or_else(|| Error::Build("profile has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".profile-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    create_symlink(target, &tmp)?;
    fs::rename(&tmp, link)?;
    File::open(parent)?.sync_all()?;
    Ok(())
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
            vec![SeedOrigin {
                kind: OriginKind::HostPath,
                location: source.to_string_lossy().into_owned(),
            }]
        );
        assert_eq!(record.provenance(), Provenance::LocalFile);
        // A pinned fetch of the same bytes outranks the host copy.
        store
            .record_seed_origin(
                &logical,
                &SeedOrigin {
                    kind: OriginKind::Fetched,
                    location: "https://example.invalid/helper".into(),
                },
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
        ] {
            let origin = SeedOrigin {
                kind: OriginKind::HostPath,
                location: location.into(),
            };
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
}

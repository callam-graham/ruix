//! Seed provenance records and the trust inventory.
//!
//! The `seeds` table identifies registered bytes; `seed_origins` records where
//! those bytes were obtained. Origins are raw facts (a URL whose download was
//! verified, or the lexically normalized host path given to `import-seed`);
//! classification into trust categories happens at query time so the recorded
//! data stays factual.
use super::{Error, Result, Store};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Component, Path, PathBuf};

/// How a seed's bytes entered the store on one import.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OriginKind {
    /// Downloaded by `fetch-source` and verified against its pinned SHA-256.
    Fetched,
    /// Copied from a host filesystem path by `import-seed`.
    HostPath,
}
impl OriginKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fetched => "fetched",
            Self::HostPath => "host-path",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "fetched" => Some(Self::Fetched),
            "host-path" => Some(Self::HostPath),
            _ => None,
        }
    }
}

/// What the importer declared the seed bytes to be. Phase 7 gates require
/// every remaining fetched seed to be source; binary downloads are
/// trust-reduction targets just like host copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeedContent {
    /// Upstream source (archives, patches, configuration).
    Source,
    /// Executable or prebuilt bytes (toolchains, loaders, helper binaries).
    Binary,
    /// Not declared by the importer.
    #[default]
    Unknown,
}
impl SeedContent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Binary => "binary",
            Self::Unknown => "unknown",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "source" => Some(Self::Source),
            "binary" => Some(Self::Binary),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SeedOrigin {
    pub kind: OriginKind,
    /// URL for fetched seeds; lexically normalized absolute host path for host
    /// imports (symlinks are not resolved; a differing canonical path is
    /// recorded as a second origin).
    pub location: String,
    /// Declared content of the bytes for this origin.
    pub content: SeedContent,
}
impl SeedOrigin {
    pub fn new(kind: OriginKind, location: impl Into<String>) -> Self {
        Self {
            kind,
            location: location.into(),
            content: SeedContent::Unknown,
        }
    }
}

/// Trust classification of a seed, strongest recorded provenance first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Provenance {
    /// Fetched from a URL and pinned by hash: replaceable by a source chain.
    Fetched,
    /// Copied from a host system directory (/usr, /lib, /lib64, /bin, ...):
    /// raw host binaries such as make, mawk, the glibc loader, CRT objects.
    HostSystem,
    /// Copied from another host path: local build outputs (ruix-*-build
    /// helpers, Buildroot outputs) or archives downloaded outside the store.
    LocalFile,
    /// Registered before provenance recording existed, or without an origin.
    Unrecorded,
    /// Referenced by a derivation but not registered in the inspected store.
    Unregistered,
}
impl Provenance {
    pub const ALL: [Self; 5] = [
        Self::Fetched,
        Self::HostSystem,
        Self::LocalFile,
        Self::Unrecorded,
        Self::Unregistered,
    ];
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fetched => "fetched",
            Self::HostSystem => "host-system",
            Self::LocalFile => "local-file",
            Self::Unrecorded => "unrecorded",
            Self::Unregistered => "unregistered",
        }
    }
    /// Seeds whose bytes come from the build host rather than a pinned
    /// upstream download; these are the Phase 7 R1 trust-reduction targets.
    pub fn is_host_provided(&self) -> bool {
        matches!(self, Self::HostSystem | Self::LocalFile)
    }
}

const HOST_SYSTEM_PREFIXES: &[&str] = &[
    "/usr/", "/lib/", "/lib32/", "/lib64/", "/libx32/", "/bin/", "/sbin/", "/etc/", "/opt/",
];

/// Make a path absolute against the current directory and resolve `.` and
/// `..` lexically, without following symlinks. `..` at the root stays at the
/// root, as the kernel resolves it.
pub fn normalize_host_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut out = PathBuf::from("/");
    for component in absolute.components() {
        match component {
            Component::RootDir | Component::Prefix(_) | Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    Ok(out)
}

/// Classify one recorded origin. Host locations are normalized again so that
/// origins recorded before normalization (e.g. `/usr/../home/x`) classify by
/// the directory they actually name.
pub fn classify_origin(origin: &SeedOrigin) -> Provenance {
    match origin.kind {
        OriginKind::Fetched => Provenance::Fetched,
        OriginKind::HostPath => {
            let location = if origin.location.starts_with('/') {
                normalize_host_path(Path::new(&origin.location))
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| origin.location.clone())
            } else {
                // A relative recorded location has no reliable meaning.
                return Provenance::LocalFile;
            };
            if HOST_SYSTEM_PREFIXES.iter().any(|p| location.starts_with(p)) {
                Provenance::HostSystem
            } else {
                Provenance::LocalFile
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedRecord {
    pub path: String,
    pub sha256: String,
    pub name: String,
    /// Sorted, unique origins of every recorded import of these bytes.
    pub origins: Vec<SeedOrigin>,
}
impl SeedRecord {
    /// The strongest recorded provenance: a pinned fetch outranks host copies.
    pub fn provenance(&self) -> Provenance {
        self.origins
            .iter()
            .map(classify_origin)
            .min()
            .unwrap_or(Provenance::Unrecorded)
    }
    /// The declared content of the bytes: `Source` or `Binary` when any origin
    /// declared it (a conflicting declaration is rejected at import), else
    /// `Unknown`.
    pub fn content(&self) -> SeedContent {
        self.origins
            .iter()
            .map(|o| o.content)
            .min()
            .unwrap_or(SeedContent::Unknown)
    }
    /// A Phase 7 "fetched source" seed: its strongest provenance is a verified
    /// download and it was declared as source.
    pub fn is_fetched_source(&self) -> bool {
        self.provenance() == Provenance::Fetched && self.content() == SeedContent::Source
    }
}

/// Insert one origin row. A declared content conflicting with an earlier
/// declaration for the same bytes is an error; `Unknown` never overrides a
/// declaration, and a declaration fills in an earlier `Unknown`.
pub(crate) fn record_seed_origin(
    db: &Connection,
    logical: &str,
    origin: &SeedOrigin,
) -> Result<()> {
    let declared: Vec<String> = {
        let mut stmt = db.prepare(
            "SELECT DISTINCT content FROM seed_origins WHERE path=?1 AND content != 'unknown'",
        )?;
        stmt.query_map(params![logical], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<_, _>>()?
    };
    if origin.content != SeedContent::Unknown
        && declared.iter().any(|d| d != origin.content.as_str())
    {
        return Err(Error::InvalidSeed(format!(
            "{logical} was already declared {}; refusing to declare it {}",
            declared.join(","),
            origin.content.as_str()
        )));
    }
    let existing: Option<String> = db
        .query_row(
            "SELECT content FROM seed_origins WHERE path=?1 AND kind=?2 AND location=?3",
            params![logical, origin.kind.as_str(), origin.location],
            |r| r.get(0),
        )
        .optional()?;
    match existing {
        None => {
            db.execute(
                "INSERT INTO seed_origins(path,kind,location,content) VALUES (?1,?2,?3,?4)",
                params![
                    logical,
                    origin.kind.as_str(),
                    origin.location,
                    origin.content.as_str()
                ],
            )?;
        }
        Some(content) if content == "unknown" && origin.content != SeedContent::Unknown => {
            db.execute(
                "UPDATE seed_origins SET content=?4 WHERE path=?1 AND kind=?2 AND location=?3",
                params![
                    logical,
                    origin.kind.as_str(),
                    origin.location,
                    origin.content.as_str()
                ],
            )?;
        }
        Some(_) => {}
    }
    Ok(())
}

impl Store {
    #[cfg(test)]
    pub(crate) fn record_seed_origin(&self, logical: &str, origin: &SeedOrigin) -> Result<()> {
        record_seed_origin(&self.db, logical, origin)
    }
    /// Whether these bytes already have a verified-download origin at `url`.
    pub(crate) fn has_fetched_origin(&self, logical: &str, url: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM seed_origins WHERE path=?1 AND kind='fetched' AND location=?2)",
            params![logical, url],
            |r| r.get(0),
        )?)
    }
    fn seed_origins(&self, logical: &str) -> Result<Vec<SeedOrigin>> {
        if !self.has_table("seed_origins")? {
            return Ok(Vec::new());
        }
        let content_column = self.has_column("seed_origins", "content")?;
        let sql = if content_column {
            "SELECT kind, location, content FROM seed_origins WHERE path=?1 ORDER BY kind, location"
        } else {
            "SELECT kind, location, 'unknown' FROM seed_origins WHERE path=?1 ORDER BY kind, location"
        };
        let mut stmt = self.db.prepare(sql)?;
        let rows = stmt.query_map(params![logical], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut origins = Vec::new();
        for row in rows {
            let (kind, location, content) = row?;
            // Unknown kinds (from a newer ruix) are skipped, not misclassified.
            if let Some(kind) = OriginKind::parse(&kind) {
                origins.push(SeedOrigin {
                    kind,
                    location,
                    content: SeedContent::parse(&content).unwrap_or_default(),
                });
            }
        }
        origins.sort();
        Ok(origins)
    }
    /// The registered seed at a logical store path, with its recorded origins.
    pub fn seed_record(&self, logical: &str) -> Result<Option<SeedRecord>> {
        if !self.has_table("seeds")? {
            return Ok(None);
        }
        let row: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT sha256, name FROM seeds WHERE path=?1",
                params![logical],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(sha256, name)| {
            Ok(SeedRecord {
                path: logical.into(),
                sha256,
                name,
                origins: self.seed_origins(logical)?,
            })
        })
        .transpose()
    }
    /// Every registered seed, ordered by logical store path.
    pub fn seed_records(&self) -> Result<Vec<SeedRecord>> {
        if !self.has_table("seeds")? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .db
            .prepare("SELECT path, sha256, name FROM seeds ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<Vec<(String, String, String)>, _>>()?;
        drop(stmt);
        rows.into_iter()
            .map(|(path, sha256, name)| {
                Ok(SeedRecord {
                    origins: self.seed_origins(&path)?,
                    path,
                    sha256,
                    name,
                })
            })
            .collect()
    }
}

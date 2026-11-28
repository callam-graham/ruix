//! Seed provenance records and the trust inventory.
//!
//! The `seeds` table identifies registered bytes; `seed_origins` records where
//! those bytes were obtained. Origins are raw facts (a fetched URL or the
//! absolute host path given to `import-seed`); classification into trust
//! categories happens at query time so the recorded data stays factual.
use super::{Result, Store};
use rusqlite::{OptionalExtension, params};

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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SeedOrigin {
    pub kind: OriginKind,
    /// URL for fetched seeds, absolute (unresolved) host path for host imports.
    pub location: String,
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

/// Classify one recorded origin.
pub fn classify_origin(origin: &SeedOrigin) -> Provenance {
    match origin.kind {
        OriginKind::Fetched => Provenance::Fetched,
        OriginKind::HostPath
            if HOST_SYSTEM_PREFIXES
                .iter()
                .any(|p| origin.location.starts_with(p)) =>
        {
            Provenance::HostSystem
        }
        OriginKind::HostPath => Provenance::LocalFile,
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
}

impl Store {
    pub(crate) fn record_seed_origin(&self, logical: &str, origin: &SeedOrigin) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO seed_origins(path,kind,location) VALUES (?1,?2,?3)",
            params![logical, origin.kind.as_str(), origin.location],
        )?;
        Ok(())
    }
    fn seed_origins(&self, logical: &str) -> Result<Vec<SeedOrigin>> {
        let mut stmt = self.db.prepare(
            "SELECT kind, location FROM seed_origins WHERE path=?1 ORDER BY kind, location",
        )?;
        let rows = stmt.query_map(params![logical], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut origins = Vec::new();
        for row in rows {
            let (kind, location) = row?;
            // Unknown kinds (from a newer ruix) are skipped, not misclassified.
            if let Some(kind) = OriginKind::parse(&kind) {
                origins.push(SeedOrigin { kind, location });
            }
        }
        origins.sort();
        Ok(origins)
    }
    /// The registered seed at a logical store path, with its recorded origins.
    pub fn seed_record(&self, logical: &str) -> Result<Option<SeedRecord>> {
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

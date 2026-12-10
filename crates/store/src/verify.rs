//! `ruix store verify [--repair]` (Phase 14), after `guix gc --verify`:
//! every registered output must match its recorded content hash and
//! every seed its pinned SHA-256. With repair, a corrupt or missing output
//! is replaced by a trusted substitute with the same content hash, and a
//! corrupt seed is fetched again from its recorded origins or the source
//! mirrors. The database does not change: the replacement is the same
//! content, so every reference stays valid.

use super::build::{content_hash, mirror_url, set_epoch_mtime, verify_read_only};
use super::{Error, Result, Store, hash_file};
use rusqlite::params;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// What a verification found and did.
#[derive(Debug, Default)]
pub struct VerifyReport {
    /// Registered outputs and seeds checked.
    pub checked: usize,
    /// Store paths that did not match, with why.
    pub corrupt: Vec<(String, String)>,
    /// Corrupt paths replaced by a good copy.
    pub repaired: Vec<String>,
}

/// How to repair: a substituter for outputs, mirrors for seeds.
pub struct Repair<'a> {
    pub substituter: Option<&'a crate::Substituter>,
    pub source_mirrors: &'a [String],
}

impl Store {
    /// Check every registered output and seed; with `repair`, replace the
    /// corrupt ones.
    pub fn verify_store(&mut self, repair: Option<Repair<'_>>) -> Result<VerifyReport> {
        if repair.is_some() {
            self.writable()?;
        }
        let mut report = VerifyReport::default();
        let outputs: Vec<(String, String)> = {
            let mut stmt = self
                .db
                .prepare("SELECT path, hash FROM outputs ORDER BY path")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        let seeds: Vec<(String, String)> = {
            let mut stmt = self
                .db
                .prepare("SELECT path, sha256 FROM seeds ORDER BY path")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        for (path, hash) in outputs {
            report.checked += 1;
            let backing = self.backing_path(&path)?;
            let problem = match fs::symlink_metadata(&backing) {
                Err(_) => Some("missing".to_string()),
                Ok(_) => match verify_read_only(&backing).and_then(|_| content_hash(&backing)) {
                    Ok(actual) if actual == hash => None,
                    Ok(actual) => Some(format!("content hash {actual}, expected {hash}")),
                    Err(e) => Some(e.to_string()),
                },
            };
            let Some(problem) = problem else { continue };
            report.corrupt.push((path.clone(), problem));
            if let Some(Repair {
                substituter: Some(substituter),
                ..
            }) = &repair
            {
                match self.repair_output(&path, &hash, substituter) {
                    Ok(()) => report.repaired.push(path),
                    Err(e) => eprintln!("ruix: cannot repair {path}: {e}"),
                }
            }
        }
        for (path, sha256) in seeds {
            report.checked += 1;
            let backing = self.backing_path(&path)?;
            let hashed = if backing.is_dir() {
                content_hash(&backing)
            } else {
                hash_file(&backing)
            };
            let problem = match hashed {
                Ok(actual) if actual == sha256 => None,
                Ok(actual) => Some(format!("sha256 {actual}, expected {sha256}")),
                Err(e) => Some(e.to_string()),
            };
            let Some(problem) = problem else { continue };
            report.corrupt.push((path.clone(), problem));
            if let Some(repair) = &repair {
                match self.repair_seed(&path, &sha256, repair.source_mirrors) {
                    Ok(()) => report.repaired.push(path),
                    Err(e) => eprintln!("ruix: cannot repair {path}: {e}"),
                }
            }
        }
        Ok(report)
    }

    /// Replace the object at `backing` with `fresh` (both in this store's
    /// file system), discarding the old one.
    fn swap_in(&self, fresh: &Path, backing: &Path) -> Result<()> {
        let quarantine = tempfile::Builder::new()
            .prefix("repair-")
            .tempdir_in(self.root.join("staging"))?;
        let old = quarantine.path().join("old");
        if fs::symlink_metadata(backing).is_ok() {
            let directory = fs::symlink_metadata(backing)?.is_dir();
            if directory {
                fs::set_permissions(backing, fs::Permissions::from_mode(0o755))?;
            }
            fs::rename(backing, &old)?;
        }
        let directory = fs::symlink_metadata(fresh)?.is_dir();
        if directory {
            fs::set_permissions(fresh, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(fresh, backing)?;
        if directory {
            fs::set_permissions(backing, fs::Permissions::from_mode(0o555))?;
        }
        set_epoch_mtime(backing)?;
        File::open(self.root.join("store"))?.sync_all()?;
        if fs::symlink_metadata(&old).is_ok() {
            super::build::remove_tree(&old)?;
        }
        Ok(())
    }

    fn repair_output(
        &mut self,
        path: &str,
        hash: &str,
        substituter: &crate::Substituter,
    ) -> Result<()> {
        let (base, info) = substituter
            .find(path)
            .ok_or_else(|| Error::Build("no trusted substitute".into()))?;
        if info.content_hash != hash {
            return Err(Error::Build(format!(
                "the substitute's content hash {} differs from the registered {hash}",
                info.content_hash
            )));
        }
        let staging = tempfile::Builder::new()
            .prefix("repair-")
            .tempdir_in(self.root.join("staging"))?;
        let fresh = staging.path().join("fresh");
        let own = BTreeSet::from([path.to_owned()]);
        self.restore_substitute(&base, &info, substituter, &own, &fresh)?;
        let backing = self.backing_path(path)?;
        self.swap_in(&fresh, &backing)?;
        eprintln!("ruix: repaired {path} from {base}");
        Ok(())
    }

    fn repair_seed(&mut self, path: &str, sha256: &str, mirrors: &[String]) -> Result<()> {
        let origins: Vec<String> = {
            let mut stmt = self.db.prepare(
                "SELECT location FROM seed_origins WHERE path=?1 AND kind='fetched' ORDER BY location",
            )?;
            stmt.query_map(params![path], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?
        };
        let urls = origins
            .into_iter()
            .chain(mirrors.iter().map(|m| mirror_url(m, sha256)));
        let mut failures = Vec::new();
        for url in urls {
            let parsed = match reqwest::Url::parse(&url) {
                Ok(u) => u,
                Err(e) => {
                    failures.push(format!("{url}: {e}"));
                    continue;
                }
            };
            let temp = match self.download(parsed) {
                Ok(t) => t,
                Err(e) => {
                    failures.push(format!("{url}: {e}"));
                    continue;
                }
            };
            let actual = hash_file(temp.path())?;
            if actual != sha256 {
                failures.push(format!("{url}: sha256 {actual}"));
                continue;
            }
            let (_, fresh) = temp.keep().map_err(|e| Error::Io(e.error))?;
            fs::set_permissions(&fresh, fs::Permissions::from_mode(0o444))?;
            let backing = self.backing_path(path)?;
            self.swap_in(&fresh, &backing)?;
            eprintln!("ruix: repaired {path} from {url}");
            return Ok(());
        }
        Err(Error::Build(format!(
            "no origin or mirror had the pinned bytes ({})",
            failures.join("; ")
        )))
    }
}

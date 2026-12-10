//! Moving store objects between stores (roadmap Phase 11): the paths a
//! store lacks, adding paths from signed archives (`ruix deploy` sends
//! the closure as substitutes signed by the deploying machine's key), and
//! copying a closure from another local store (`ruix image`).

use crate::build::{content_hash, set_epoch_mtime};
use crate::{Error, Result, Store, Substituter};
use rusqlite::{OptionalExtension, params};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

impl Substituter {
    /// Whether a trusted substitute for `path` is on one of the servers.
    pub fn has(&self, path: &str) -> bool {
        self.find(path).is_some()
    }
}

/// Copy `src` to the new path `dst`: files, directories and symlinks, with
/// their permission bits, without following symlinks.
fn copy_object(src: &Path, dst: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    let kind = meta.file_type();
    if kind.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)?;
    } else if kind.is_dir() {
        fs::create_dir(dst)?;
        fs::set_permissions(dst, fs::Permissions::from_mode(0o755))?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_object(&entry.path(), &dst.join(entry.file_name()))?;
        }
        fs::set_permissions(
            dst,
            fs::Permissions::from_mode(meta.permissions().mode() & 0o7777),
        )?;
    } else if kind.is_file() {
        fs::copy(src, dst)?;
        fs::set_permissions(
            dst,
            fs::Permissions::from_mode(meta.permissions().mode() & 0o7777),
        )?;
    } else {
        return Err(Error::Build(format!(
            "unsupported file type: {}",
            src.display()
        )));
    }
    set_epoch_mtime(dst)
}

impl Store {
    /// The paths among `paths` that this store has not registered.
    pub fn missing(&self, paths: &[String]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for path in paths {
            if !self.is_registered(path)? {
                out.push(path.clone());
            }
        }
        Ok(out)
    }

    /// Add `paths` and their runtime references from `substituter`, with
    /// the same checks as substitution (trusted signature, content hash,
    /// references first). Returns the paths of `paths` that were missing
    /// and are now added, including those that arrived as another path's
    /// references.
    pub fn add_paths(
        &mut self,
        paths: &[String],
        substituter: &Substituter,
    ) -> Result<Vec<String>> {
        self.writable()?;
        let added = self.missing(paths)?;
        for path in &added {
            if !self.is_registered(path)? {
                self.substitute_path(path, substituter, 0)?;
            }
        }
        Ok(added)
    }

    /// Copy the closure of `roots` from the local store `src`, objects and
    /// metadata, verifying each output's content hash after copying.
    pub fn copy_closure_from(&mut self, src: &Store, roots: &[String]) -> Result<Vec<String>> {
        self.writable()?;
        let mut copied = Vec::new();
        for logical in src.closure(roots)? {
            if self.is_registered(&logical)? {
                continue;
            }
            let from = src.backing_path(&logical)?;
            let seed: Option<(String, String)> = src
                .db
                .query_row(
                    "SELECT sha256, name FROM seeds WHERE path=?1",
                    params![logical],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let staging = tempfile::Builder::new()
                .prefix("copy-")
                .tempdir_in(self.root.join("staging"))?;
            let staged = staging.path().join("object");
            copy_object(&from, &staged)?;
            if let Some((sha256, name)) = seed {
                let dest = self.backing_path(&logical)?;
                fs::rename(&staged, &dest)?;
                let mut origins = src
                    .db
                    .prepare("SELECT kind, location, content FROM seed_origins WHERE path=?1")?;
                let rows = origins
                    .query_map(params![logical], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let tx = self.db.transaction()?;
                tx.execute(
                    "INSERT INTO seeds(path,sha256,name) VALUES (?1,?2,?3)",
                    params![logical, sha256, name],
                )?;
                for (kind, location, content) in rows {
                    tx.execute(
                        "INSERT OR IGNORE INTO seed_origins(path,kind,location,content) VALUES (?1,?2,?3,?4)",
                        params![logical, kind, location, content],
                    )?;
                }
                tx.commit()?;
            } else {
                let (derivation, name, hash, refs): (String, String, String, String) =
                    src.db.query_row(
                        "SELECT derivation, name, hash, refs FROM outputs WHERE path=?1",
                        params![logical],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )?;
                let actual = content_hash(&staged)?;
                if actual != hash {
                    return Err(Error::HashMismatch {
                        expected: hash,
                        actual,
                    });
                }
                let refs: Vec<String> = serde_json::from_str(&refs)
                    .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?;
                self.register_outputs(&derivation, &[(logical.clone(), name, staged, hash, refs)])?;
            }
            copied.push(logical);
        }
        Ok(copied)
    }
}

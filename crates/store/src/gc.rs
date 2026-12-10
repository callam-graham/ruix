//! Garbage collection and explicit GC roots.
//!
//! Live objects are the runtime-reference closure of every root:
//! - generation roots, the `gc-roots/<id>` links created with a generation;
//! - user roots, named `roots/<name>` links to any registered store object
//!   (output, seed or generation), used to retain bootstrap stages and other
//!   objects that no generation references.
//!
//! Collection deletes the metadata rows of the whole collected set in one
//! transaction before removing any file, so an interruption leaves only
//! unregistered files, which `recover()` removes on the next open.
use super::{Error, Result, Store, build, create_symlink, replace_symlink, valid_name};
use ruix_common::SystemManifest;
use rusqlite::{OptionalExtension, params};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::Path,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcOptions {
    /// Report what would be collected without changing anything.
    pub dry_run: bool,
    /// Collect even when the store has no roots at all. Without this, GC
    /// refuses to run on a rootless store, where it would delete every output.
    pub allow_no_roots: bool,
}

/// A named user root retaining a store object and its runtime closure.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GcRoot {
    pub name: String,
    /// Logical `/ruix/store/...` path of the retained object.
    pub path: String,
}

struct LiveSet {
    reachable: BTreeSet<String>,
    rooted_generations: BTreeSet<String>,
    root_count: usize,
}

impl Store {
    /// Retain `logical` (a registered output, seed or generation) and its
    /// runtime closure under `name`. An existing root of that name is
    /// replaced atomically. The object's closure is verified first.
    pub fn add_root(&mut self, name: &str, logical: &str) -> Result<GcRoot> {
        self.writable()?;
        if !valid_name(name) {
            return Err(Error::Build(format!("invalid root name {name:?}")));
        }
        let backing = self.backing_path(logical)?;
        if let Some(id) = self.generation_id_for_path(logical)? {
            self.generation_references(&id, &backing)?;
        } else {
            let registered: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM outputs WHERE path=?1) OR EXISTS(SELECT 1 FROM seeds WHERE path=?1)",
                params![logical],
                |r| r.get(0),
            )?;
            if !registered {
                return Err(Error::Build(format!(
                    "cannot root unregistered object {logical}"
                )));
            }
            self.closure(&[logical.to_string()])?;
        }
        let roots = self.root.join("roots");
        fs::create_dir_all(&roots)?;
        let link = roots.join(name);
        match fs::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => replace_symlink(&backing, &link)?,
            Ok(_) => return Err(Error::Build(format!("root {name} is not a symlink"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                create_symlink(&backing, &link)?;
                File::open(&roots)?.sync_all()?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(GcRoot {
            name: name.into(),
            path: logical.into(),
        })
    }

    /// Remove a user root. Its objects are collected by the next GC unless
    /// another root retains them.
    pub fn remove_root(&mut self, name: &str) -> Result<()> {
        self.writable()?;
        if !valid_name(name) {
            return Err(Error::Build(format!("invalid root name {name:?}")));
        }
        let link = self.root.join("roots").join(name);
        match fs::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => fs::remove_file(&link)?,
            Ok(_) => return Err(Error::Build(format!("root {name} is not a symlink"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(Error::Build(format!("unknown root {name}")));
            }
            Err(e) => return Err(e.into()),
        }
        File::open(self.root.join("roots"))?.sync_all()?;
        Ok(())
    }

    /// Every user root, ordered by name.
    pub fn list_roots(&self) -> Result<Vec<GcRoot>> {
        let dir = self.root.join("roots");
        let mut roots = Vec::new();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(roots),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue; // temporary link of an interrupted replacement
            }
            if !entry.file_type()?.is_symlink() {
                return Err(Error::Build(format!("root {name} is not a symlink")));
            }
            let target = fs::read_link(entry.path())?;
            roots.push(GcRoot {
                path: self.logical_for_backing(&target).ok_or_else(|| {
                    Error::Build(format!("root {name} does not name a store object"))
                })?,
                name,
            });
        }
        roots.sort();
        Ok(roots)
    }

    /// Collect unreachable outputs and generations (refusing on a rootless store).
    pub fn gc(&mut self) -> Result<Vec<String>> {
        self.gc_with(GcOptions::default())
    }

    /// What [`Store::gc`] would collect, without changing anything. Works on
    /// read-only stores.
    pub fn gc_plan(&self) -> Result<Vec<String>> {
        self.collectable(&self.live_set()?)
    }

    pub fn gc_with(&mut self, options: GcOptions) -> Result<Vec<String>> {
        self.gc_keeping(options, &[])
    }

    /// As [`Store::gc_with`], also keeping the closures of `keep`: paths a
    /// daemon client is using or has just built (temporary roots). Paths
    /// in `keep` that are not registered are ignored.
    pub fn gc_keeping(&mut self, options: GcOptions, keep: &[String]) -> Result<Vec<String>> {
        let mut live = self.live_set()?;
        let mut extra = Vec::new();
        for path in keep {
            if self.is_registered(path)? && !live.reachable.contains(path) {
                extra.push(path.clone());
            }
        }
        if !extra.is_empty() {
            live.reachable.extend(self.closure(&extra)?);
        }
        let collect = self.collectable(&live)?;
        if options.dry_run {
            return Ok(collect);
        }
        self.writable()?;
        if live.root_count == 0 && !options.allow_no_roots {
            return Err(Error::Build(
                "refusing to collect a store with no generation or user roots: every output would be deleted (add a root, or allow collection without roots)".into(),
            ));
        }
        if collect.is_empty() {
            return Ok(collect);
        }
        let tx = self.db.transaction()?;
        for logical in &collect {
            tx.execute("DELETE FROM outputs WHERE path=?1", params![logical])?;
            tx.execute("DELETE FROM generations WHERE path=?1", params![logical])?;
        }
        tx.commit()?;
        for logical in &collect {
            let path = self.backing_path(logical)?;
            match fs::symlink_metadata(&path) {
                Ok(_) => build::remove_tree(&path)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        File::open(self.root.join("store"))?.sync_all()?;
        self.collect_logs()?;
        Ok(collect)
    }

    /// Delete the build logs of derivations that no longer have a
    /// registered output.
    fn collect_logs(&self) -> Result<()> {
        let dir = self.root.join("logs");
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(());
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".log") else {
                continue;
            };
            let registered: i64 = self.db.query_row(
                "SELECT COUNT(*) FROM outputs WHERE derivation=?1",
                params![id],
                |r| r.get(0),
            )?;
            if registered == 0 {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn collectable(&self, live: &LiveSet) -> Result<Vec<String>> {
        let mut collect = Vec::new();
        if self.has_table("outputs")? {
            let mut stmt = self.db.prepare("SELECT path FROM outputs ORDER BY path")?;
            for path in stmt.query_map([], |r| r.get::<_, String>(0))? {
                let path = path?;
                if !live.reachable.contains(&path) {
                    collect.push(path);
                }
            }
        }
        for generation in self.generations()? {
            if !live.rooted_generations.contains(&generation.id) {
                collect.push(generation.path);
            }
        }
        Ok(collect)
    }

    fn live_set(&self) -> Result<LiveSet> {
        let mut live = BTreeSet::new();
        let mut rooted_generations = BTreeSet::new();
        let mut root_count = 0;
        let roots = self.root.join("gc-roots");
        if roots.exists() {
            for entry in fs::read_dir(&roots)? {
                let entry = entry?;
                let id = entry.file_name().to_string_lossy().into_owned();
                if id.starts_with('.') {
                    continue;
                }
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
                live.extend(self.generation_references(&id, &generation_path)?);
                rooted_generations.insert(id);
                root_count += 1;
            }
        }
        for root in self.list_roots()? {
            root_count += 1;
            if let Some(id) = self.generation_id_for_path(&root.path)? {
                let backing = self.backing_path(&root.path)?;
                live.extend(self.generation_references(&id, &backing)?);
                rooted_generations.insert(id);
            } else {
                live.insert(root.path);
            }
        }
        let roots: Vec<_> = live.into_iter().collect();
        let reachable = self.closure(&roots)?.into_iter().collect();
        Ok(LiveSet {
            reachable,
            rooted_generations,
            root_count,
        })
    }

    fn generation_id_for_path(&self, logical: &str) -> Result<Option<String>> {
        if !self.has_table("generations")? {
            return Ok(None);
        }
        Ok(self
            .db
            .query_row(
                "SELECT id FROM generations WHERE path=?1",
                params![logical],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Verify a generation object against its identity and recorded
    /// references before trusting the references it retains: the manifest
    /// must hash to `id`, the object must be the registered path for `id`,
    /// and `references.json` must match the database copy when recorded.
    fn generation_references(&self, id: &str, backing: &Path) -> Result<Vec<String>> {
        let row: Option<(String, Option<String>)> = if self.has_column("generations", "refs")? {
            self.db
                .query_row(
                    "SELECT path, refs FROM generations WHERE id=?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
        } else {
            self.db
                .query_row(
                    "SELECT path, NULL FROM generations WHERE id=?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
        };
        let (path, recorded) =
            row.ok_or_else(|| Error::Build(format!("generation root {id} is not registered")))?;
        if self.backing_path(&path)? != backing {
            return Err(Error::Build(format!(
                "generation root {id} does not point at its registered object"
            )));
        }
        let manifest_bytes = fs::read(backing.join("manifest.json"))?;
        let manifest: SystemManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| Error::Build(format!("invalid rooted generation manifest: {e}")))?;
        manifest.validate()?;
        if manifest.id()? != id {
            return Err(Error::Build(format!(
                "generation {id}: manifest does not match its identity"
            )));
        }
        let references_bytes = fs::read(backing.join("references.json"))?;
        let references: Vec<String> = serde_json::from_slice(&references_bytes)
            .map_err(|e| Error::Build(format!("invalid rooted generation references: {e}")))?;
        if let Some(recorded) = recorded {
            let recorded: Vec<String> = serde_json::from_str(&recorded)
                .map_err(|e| Error::Build(format!("invalid recorded references: {e}")))?;
            if recorded != references {
                return Err(Error::Build(format!(
                    "generation {id}: references.json differs from the recorded references"
                )));
            }
        }
        Ok(references)
    }

    fn logical_for_backing(&self, target: &Path) -> Option<String> {
        let relative = target.strip_prefix(self.root.join("store")).ok()?;
        let mut components = relative.components();
        let first = components.next()?.as_os_str().to_str()?.to_string();
        if components.next().is_some() {
            return None;
        }
        let logical = format!("/ruix/store/{first}");
        self.backing_path(&logical).ok()?;
        Some(logical)
    }
}

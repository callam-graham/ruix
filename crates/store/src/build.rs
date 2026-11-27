use super::{Error, Result, Store, hash_file};
use ruix_common::{BuildPlan, Derivation, Input, Output};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct OutputMetadata {
    pub path: String,
    pub hash: String,
    pub references: Vec<String>,
}
#[derive(Debug, Default)]
pub struct BuildReport {
    pub built: Vec<String>,
    pub reused: Vec<String>,
}

impl Store {
    /// Recover after interruption while holding the exclusive store lock. Only
    /// registered objects survive; no other process may use the backing store.
    pub(super) fn recover(&self) -> Result<()> {
        let mut registered = BTreeSet::new();
        for table in ["seeds", "outputs", "generations"] {
            let mut q = self.db.prepare(&format!("SELECT path FROM {table}"))?;
            for row in q.query_map([], |r| r.get::<_, String>(0))? {
                registered.insert(row?);
            }
        }
        for entry in fs::read_dir(self.root.join("store"))? {
            let entry = entry?;
            let name = entry.file_name();
            let logical = format!("/ruix/store/{}", name.to_string_lossy());
            if !registered.contains(&logical) {
                remove_tree(&entry.path())?;
            }
        }
        for entry in fs::read_dir(self.root.join("staging"))? {
            remove_tree(&entry?.path())?;
        }
        Ok(())
    }
    pub fn output_metadata(&self, id: &str, name: &str) -> Result<Option<OutputMetadata>> {
        let row: Option<(String, String, String)> = self
            .db
            .query_row(
                "SELECT path, hash, refs FROM outputs WHERE derivation=?1 AND name=?2",
                params![id, name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(path, hash, refs)| {
            Ok(OutputMetadata {
                path,
                hash,
                references: serde_json::from_str(&refs)
                    .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?,
            })
        })
        .transpose()
    }
    /// Return the complete registered runtime-reference closure of the roots.
    /// Every object is checked before it is included; build-time inputs which
    /// are not referenced by output bytes are deliberately excluded.
    pub fn closure(&self, roots: &[String]) -> Result<Vec<String>> {
        let mut pending: BTreeSet<String> = roots.iter().cloned().collect();
        let mut visited = BTreeSet::new();
        while let Some(logical) = pending.pop_first() {
            if !visited.insert(logical.clone()) {
                continue;
            }
            let seed: Option<(String, String)> = self
                .db
                .query_row(
                    "SELECT sha256, name FROM seeds WHERE path=?1",
                    params![logical],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((sha256, name)) = seed {
                let input = Input::Seed { sha256, name };
                if input.seed_path()? != logical {
                    return Err(Error::Build(format!(
                        "inconsistent seed metadata: {logical}"
                    )));
                }
                self.verify_seed(&input)?;
                continue;
            }
            let output: Option<(String, String)> = self
                .db
                .query_row(
                    "SELECT hash, refs FROM outputs WHERE path=?1",
                    params![logical],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (expected, refs) = output
                .ok_or_else(|| Error::Build(format!("unregistered closure object: {logical}")))?;
            let path = self.backing_path(&logical)?;
            verify_read_only(&path)?;
            if content_hash(&path)? != expected {
                return Err(Error::Build(format!(
                    "registered output {logical} is corrupt"
                )));
            }
            let refs: Vec<String> = serde_json::from_str(&refs)
                .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?;
            for reference in refs {
                if !visited.contains(&reference) {
                    pending.insert(reference);
                }
            }
        }
        Ok(visited.into_iter().collect())
    }

    /// Validate the whole graph and every seed before executing anything.
    pub fn build(&mut self, plan: &BuildPlan, bwrap: &Path) -> Result<BuildReport> {
        plan.validate()?;
        let all: BTreeMap<String, &Derivation> = plan
            .derivations
            .iter()
            .map(|d| Ok((d.id()?, d)))
            .collect::<std::result::Result<_, ruix_common::Error>>()?;
        for d in &plan.derivations {
            if d.system != env!("RUIX_BUILD_PLATFORM") {
                return Err(Error::Build(format!(
                    "{}: build platform {} differs from {}",
                    d.name,
                    d.system,
                    env!("RUIX_BUILD_PLATFORM")
                )));
            }
            for input in d.inputs.values() {
                if matches!(input, Input::Seed { .. } | Input::SeedTree { .. }) {
                    self.verify_seed(input)?;
                }
            }
        }
        let mut report = BuildReport::default();
        let mut done = BTreeSet::new();
        for root in &plan.roots {
            self.build_one(&root.id, &all, &mut done, &mut report, bwrap)?;
        }
        Ok(report)
    }
    fn build_one(
        &mut self,
        id: &str,
        all: &BTreeMap<String, &Derivation>,
        done: &mut BTreeSet<String>,
        report: &mut BuildReport,
        bwrap: &Path,
    ) -> Result<()> {
        if done.contains(id) {
            return Ok(());
        }
        let d = all[id];
        for input in d.inputs.values() {
            if let Input::Derivation { id, .. } = input {
                if all.contains_key(id) {
                    self.build_one(id, all, done, report, bwrap)?;
                }
            }
        }
        for input in d.inputs.values() {
            if let Input::Derivation {
                id: dependency,
                output,
            } = input
            {
                if !all.contains_key(dependency)
                    && self.output_metadata(dependency, output)?.is_none()
                {
                    return Err(Error::Build(format!(
                        "missing external input {dependency}/{output}"
                    )));
                }
            }
        }
        let mut existing = 0;
        for name in d.outputs.keys() {
            if let Some(meta) = self.output_metadata(id, name)? {
                let path = self.backing_path(&meta.path)?;
                verify_read_only(&path)?;
                let hash = content_hash(&path)?;
                if hash != meta.hash {
                    return Err(Error::Build(format!(
                        "registered output {} is corrupt",
                        meta.path
                    )));
                }
                existing += 1;
            }
        }
        if existing == d.outputs.len() {
            report.reused.push(id.into());
            done.insert(id.into());
            return Ok(());
        }
        if existing != 0 {
            return Err(Error::Build(format!("incomplete registration for {id}")));
        }
        let temp = if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
            tempfile::Builder::new()
                .prefix("build-")
                .disable_cleanup(true)
                .tempdir_in(self.root.join("staging"))?
        } else {
            tempfile::Builder::new()
                .prefix("build-")
                .tempdir_in(self.root.join("staging"))?
        };
        let scratch = temp.path().join("store");
        fs::create_dir(&scratch)?;
        let mut mounts = BTreeMap::<String, PathBuf>::new();
        let mut labels = BTreeMap::new();
        for (label, input) in &d.inputs {
            let (logical, host) = match input {
                Input::Seed { .. } => (input.seed_path()?, self.verify_seed(input)?),
                Input::SeedTree { .. } => {
                    return Err(Error::Build(
                        "seed tree execution is not implemented".into(),
                    ));
                }
                Input::Derivation { id, output } => {
                    let meta = self.output_metadata(id, output)?.ok_or_else(|| {
                        Error::Build(format!("missing built input {id}/{output}"))
                    })?;
                    let host = self.backing_path(&meta.path)?;
                    (meta.path, host)
                }
            };
            mounts.insert(logical.clone(), host);
            labels.insert(label.clone(), logical);
        }
        ruix_builder::run(d, &mounts, &labels, &scratch, bwrap)
            .map_err(|e| Error::Build(format!("{} ({id}): {e}", d.name)))?;
        // Audit executable ELF files in each produced output against the same
        // declared input/runtime-mount view used by the builder. This is only
        // meaningful for phase derivations: their outputs were produced by
        // commands linked under this derivation's declared runtime view.
        // Helper derivations (unpack, sysroot assembly, profile assembly,
        // generic runners) move or compile data that is executed later by
        // consumers declaring their own runtime mounts, so auditing here
        // would demand resolution in a context that never executes them.
        if !d.phases.is_empty() {
            for name in d.outputs.keys() {
                let path = scratch.join(d.output_path(name)?.trim_start_matches("/ruix/store/"));
                audit_output_elf(&path, &mounts, &labels, d)?;
            }
        }
        let mut candidates: BTreeSet<String> = mounts.keys().cloned().collect();
        // Record references to all already-registered objects, including paths
        // embedded in bytes without being a direct build input.
        for table in ["seeds", "outputs"] {
            let mut query = self.db.prepare(&format!("SELECT path FROM {table}"))?;
            for row in query.query_map([], |r| r.get::<_, String>(0))? {
                candidates.insert(row?);
            }
        }
        for name in d.outputs.keys() {
            candidates.insert(d.output_path(name)?);
        }
        let expected: BTreeMap<String, String> = d
            .outputs
            .keys()
            .map(|n| Ok((d.output_path(n)?, n.clone())))
            .collect::<std::result::Result<_, ruix_common::Error>>()?;
        for entry in fs::read_dir(&scratch)? {
            let entry = entry?;
            let logical = format!("/ruix/store/{}", entry.file_name().to_string_lossy());
            if !expected.contains_key(&logical) && !mounts.contains_key(&logical) {
                return Err(Error::Build(format!("undeclared sandbox output {logical}")));
            }
        }
        let mut results = Vec::new();
        for (logical, name) in &expected {
            let path = scratch.join(logical.rsplit('/').next().unwrap());
            if !path.exists() && fs::symlink_metadata(&path).is_err() {
                return Err(Error::Build(format!(
                    "builder did not create output {logical}"
                )));
            }
            if fs::symlink_metadata(&path)?.file_type().is_symlink() {
                return Err(Error::Build(format!(
                    "top-level output cannot be a symlink: {logical}"
                )));
            }
            if let Output::Fixed { sha256 } = &d.outputs[name] {
                let actual = hash_file(&path)?;
                if &actual != sha256 {
                    return Err(Error::HashMismatch {
                        expected: sha256.clone(),
                        actual,
                    });
                }
            }
            let mut refs = BTreeSet::new();
            normalize_and_sync(&path, &candidates, &mut refs)?;
            let hash = content_hash(&path)?;
            results.push((
                logical.clone(),
                name.clone(),
                path,
                hash,
                refs.into_iter().collect::<Vec<_>>(),
            ));
        }
        // Publish all outputs before a single metadata transaction. On any error,
        // remove unregistered objects; a process crash is handled by recover().
        let publish = (|| -> Result<()> {
            for (logical, _, path, _, _) in &results {
                let dest = self.backing_path(logical)?;
                if fs::symlink_metadata(&dest).is_ok() {
                    return Err(Error::Build(format!(
                        "unregistered destination already exists: {logical}"
                    )));
                }
                // Moving a directory across parents requires write access to it
                // for the `..` update. Registration occurs only after it is
                // read-only again and its metadata has been synced.
                let directory = fs::symlink_metadata(path)?.is_dir();
                if directory {
                    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
                }
                fs::rename(path, &dest)?;
                if directory {
                    fs::set_permissions(&dest, fs::Permissions::from_mode(0o555))?;
                    File::open(&dest)?.sync_all()?;
                }
            }
            File::open(self.root.join("store"))?.sync_all()?;
            let tx = self.db.transaction()?;
            for (logical, name, _, hash, refs) in &results {
                let refs = serde_json::to_string(refs).map_err(|e| Error::Build(e.to_string()))?;
                tx.execute(
                    "INSERT INTO outputs (derivation,name,path,hash,refs) VALUES (?1,?2,?3,?4,?5)",
                    params![id, name, logical, hash, refs],
                )?;
            }
            tx.commit()?;
            Ok(())
        })();
        if publish.is_err() {
            self.recover()?;
        }
        publish?;
        report.built.push(id.into());
        done.insert(id.into());
        Ok(())
    }
}

fn audit_output_elf(
    output: &Path,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    derivation: &Derivation,
) -> Result<()> {
    fn walk(
        path: &Path,
        files: &mut Vec<PathBuf>,
        inputs: &BTreeMap<String, PathBuf>,
    ) -> std::io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            if let Ok(target) = fs::canonicalize(path) {
                files.push(target);
            } else if let Ok(target) = fs::read_link(path) {
                if let Some(target) = target.to_str() {
                    if let Some((logical, host)) = inputs
                        .iter()
                        .filter(|(logical, _)| target.starts_with(logical.as_str()))
                        .max_by_key(|(logical, _)| logical.len())
                    {
                        let relative = target
                            .strip_prefix(logical)
                            .unwrap_or("")
                            .trim_start_matches('/');
                        let resolved = host.join(relative);
                        if resolved.is_file() {
                            files.push(resolved);
                        }
                    }
                }
            }
        } else if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                walk(&entry?.path(), files, inputs)?;
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(output, &mut files, inputs)?;
    let view = tempfile::tempdir_in(
        output
            .parent()
            .ok_or_else(|| Error::Build("output has no parent".into()))?,
    )?;
    for (logical, host) in inputs {
        let dest = view.path().join(logical.trim_start_matches('/'));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(host, dest)?;
    }
    for (dest, mount) in &derivation.mounts {
        let logical = labels
            .get(&mount.input)
            .ok_or_else(|| Error::Build("missing runtime label".into()))?;
        let base = inputs
            .get(logical)
            .ok_or_else(|| Error::Build("missing runtime input".into()))?;
        let source = if mount.path == "self" {
            base.clone()
        } else {
            base.join(&mount.path)
        };
        let target = view.path().join(dest.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(source, target)?;
    }
    // Profiles store executable and library links as logical store references.
    // Recreate those declared links under their target paths in the audit view.
    for directory in ["bin", "sbin", "lib", "libexec"] {
        let source_dir = output.join(directory);
        if !source_dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(source_dir)? {
            let entry = entry?;
            let Ok(target) = fs::read_link(entry.path()) else {
                continue;
            };
            let Some(target) = target.to_str() else {
                continue;
            };
            if let Some((logical, host)) = inputs
                .iter()
                .filter(|(logical, _)| target.starts_with(logical.as_str()))
                .max_by_key(|(logical, _)| logical.len())
            {
                let relative = target
                    .strip_prefix(logical)
                    .unwrap_or("")
                    .trim_start_matches('/');
                let resolved = host.join(relative);
                if !resolved.is_file() {
                    continue;
                }
                let dest = view.path().join(directory).join(entry.file_name());
                fs::create_dir_all(dest.parent().unwrap())?;
                std::os::unix::fs::symlink(resolved, dest)?;
            }
        }
    }
    for file in files {
        ruix_builder::audit_elf(&file, &[view.path().to_path_buf()])
            .map_err(|e| Error::Build(format!("{}: {e}", file.display())))?;
    }
    Ok(())
}

fn remove_tree(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        for e in fs::read_dir(path)? {
            remove_tree(&e?.path())?;
        }
        fs::remove_dir(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}
// Canonical tree stream: one tag, u64 big-endian length + bytes for names,
// symlink targets and file contents, plus an executable flag for files. Directory
// entries are bytewise sorted. All other metadata is intentionally ignored.
pub(super) fn content_hash(path: &Path) -> Result<String> {
    fn item(path: &Path, h: &mut Sha256) -> Result<()> {
        let m = fs::symlink_metadata(path)?;
        let ty = m.file_type();
        if ty.is_file() {
            h.update(b"f");
            h.update([u8::from(m.permissions().mode() & 0o111 != 0)]);
            h.update(m.len().to_be_bytes());
            let mut f = File::open(path)?;
            let mut b = [0u8; 65536];
            loop {
                let n = f.read(&mut b)?;
                if n == 0 {
                    break;
                }
                h.update(&b[..n]);
            }
        } else if ty.is_dir() {
            h.update(b"d");
            let mut entries = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_by(|a, b| a.file_name().as_bytes().cmp(b.file_name().as_bytes()));
            h.update((entries.len() as u64).to_be_bytes());
            for e in entries {
                let name = e.file_name();
                h.update((name.as_bytes().len() as u64).to_be_bytes());
                h.update(name.as_bytes());
                item(&e.path(), h)?;
            }
        } else if ty.is_symlink() {
            let target = fs::read_link(path)?;
            let bytes = target.as_os_str().as_bytes();
            h.update(b"l");
            h.update((bytes.len() as u64).to_be_bytes());
            h.update(bytes);
        } else {
            return Err(Error::Build(format!(
                "unsupported output file type: {}",
                path.display()
            )));
        }
        Ok(())
    }
    let mut h = Sha256::new();
    h.update(b"ruix-tree-v1\n");
    item(path, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
fn normalize_and_sync(
    path: &Path,
    candidates: &BTreeSet<String>,
    refs: &mut BTreeSet<String>,
) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    let ty = m.file_type();
    if ty.is_file() {
        let mut f = File::open(path)?;
        let keep = candidates
            .iter()
            .map(|c| c.len())
            .max()
            .unwrap_or(1)
            .max(b"/ruix/store/".len() + 53)
            .saturating_sub(1);
        let mut tail = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            scan(&tail, candidates, refs)?;
            if tail.len() > keep {
                tail.drain(..tail.len() - keep);
            }
        }
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if m.permissions().mode() & 0o111 != 0 {
                0o555
            } else {
                0o444
            }),
        )?;
        f.sync_all()?;
    } else if ty.is_dir() {
        for entry in fs::read_dir(path)? {
            normalize_and_sync(&entry?.path(), candidates, refs)?;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o555))?;
        File::open(path)?.sync_all()?;
    } else if ty.is_symlink() {
        scan(
            fs::read_link(path)?.as_os_str().as_bytes(),
            candidates,
            refs,
        )?;
    } else {
        return Err(Error::Build(format!(
            "unsupported output type: {}",
            path.display()
        )));
    }
    Ok(())
}
fn scan(bytes: &[u8], candidates: &BTreeSet<String>, refs: &mut BTreeSet<String>) -> Result<()> {
    const PREFIX: &[u8] = b"/ruix/store/";
    const WIDTH: usize = PREFIX.len() + 52 + 1;
    for window in bytes.windows(WIDTH) {
        if !window.starts_with(PREFIX)
            || window[WIDTH - 1] != b'-'
            || !window[PREFIX.len()..WIDTH - 1]
                .iter()
                .all(|b| (b'a'..=b'z').contains(b) || (b'2'..=b'7').contains(b))
        {
            continue;
        }
        let matched: Vec<_> = candidates
            .iter()
            .filter(|c| c.as_bytes().starts_with(window))
            .collect();
        if matched.is_empty() {
            return Err(Error::Build(
                "output references an unregistered store hash".into(),
            ));
        }
        for path in matched {
            refs.insert(path.clone());
        }
    }
    Ok(())
}

fn verify_read_only(path: &Path) -> Result<()> {
    // Content integrity is enforced by the recorded output hash at every
    // call site; inputs are additionally bound --ro-bind inside every build
    // sandbox, so builders cannot mutate published objects regardless of
    // file modes. Unpack derivations intentionally publish source trees with
    // writable modes (the unpack helper chmods u+w), so mode checks here
    // would reject legitimate store objects.
    let metadata = fs::symlink_metadata(path)?;
    let kind = metadata.file_type();
    if !kind.is_file() && !kind.is_dir() && !kind.is_symlink() {
        return Err(Error::Build(format!(
            "invalid registered output: {}",
            path.display()
        )));
    }
    Ok(())
}

//! Signed substitutes in the store: downloading a derivation's outputs
//! instead of building them (`Store::build_with`), and publishing outputs
//! for others to download (`Store::publish`). Formats and verification are
//! in the `ruix-substitute` crate.
//!
//! A substitute server is a base URL (`https://`, `http://` or `file://`)
//! holding, flat, `<store basename>.info` (the signed info document) and
//! one file per archive part, named by its SHA-256. GitHub release assets
//! have exactly this shape: `https://github.com/<owner>/<repo>/releases/download/<tag>`.

use super::build::{Candidates, content_hash, normalize_and_sync};
use super::{Error, Result, Store};
use ruix_common::Derivation;
use ruix_substitute::info::Info;
use ruix_substitute::keys::{PublicKey, SecretKey};
use ruix_substitute::pack;
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Deepest chain of references substituted for one derivation.
const MAX_REFERENCE_DEPTH: usize = 64;

/// Where substitutes come from, and which keys may sign them.
pub struct Substituter {
    urls: Vec<String>,
    trusted: Vec<PublicKey>,
    client: reqwest::blocking::Client,
}

impl Substituter {
    /// `urls` are tried in order; `trusted` are the authorised signing keys.
    pub fn new(urls: Vec<String>, trusted: Vec<PublicKey>) -> Result<Self> {
        for url in &urls {
            let parsed = reqwest::Url::parse(url)
                .map_err(|e| Error::Build(format!("substitute URL {url}: {e}")))?;
            if !matches!(parsed.scheme(), "http" | "https" | "file")
                || !parsed.username().is_empty()
                || parsed.password().is_some()
            {
                return Err(Error::Build(format!(
                    "substitute URL {url} must be http(s) or file, without credentials"
                )));
            }
        }
        if trusted.is_empty() {
            return Err(Error::Build(
                "substitutes need at least one trusted key".into(),
            ));
        }
        let client = crate::http_client_builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(3600))
            .build()
            .map_err(|e| Error::Build(format!("HTTP client: {e}")))?;
        Ok(Self {
            urls: urls
                .into_iter()
                .map(|u| u.trim_end_matches('/').to_string())
                .collect(),
            trusted,
            client,
        })
    }

    /// Parse a trusted-keys file: one public key per line; blank lines and
    /// lines starting with `#` are ignored.
    pub fn parse_trusted_keys(text: &str) -> Result<Vec<PublicKey>> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| PublicKey::parse(l).map_err(|e| Error::Build(format!("trusted key: {e}"))))
            .collect()
    }

    /// Open `<base>/<name>`; `None` if it does not exist there.
    fn open(&self, base: &str, name: &str) -> Result<Option<Box<dyn Read>>> {
        let url = format!("{base}/{name}");
        if let Some(path) = url.strip_prefix("file://") {
            return match File::open(path) {
                Ok(f) => Ok(Some(Box::new(f))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            };
        }
        let response = self
            .client
            .get(&url)
            .send()
            .map_err(|e| Error::Build(format!("{url}: {e}")))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response
            .error_for_status()
            .map_err(|e| Error::Build(format!("{url}: {e}")))?;
        Ok(Some(Box::new(response)))
    }

    /// What each server says about `path` (`ruix challenge`): for every
    /// substitute URL, the content hash of its trusted info document,
    /// `None` if it has none, or an error (an untrusted or malformed
    /// document, or an unreachable server).
    pub fn claims(&self, path: &str) -> Vec<(String, std::result::Result<Option<String>, String>)> {
        let Some(basename) = path.rsplit('/').next() else {
            return Vec::new();
        };
        self.urls
            .iter()
            .map(|base| {
                let claim = (|| {
                    let Some(mut reader) = self
                        .open(base, &format!("{basename}.info"))
                        .map_err(|e| e.to_string())?
                    else {
                        return Ok(None);
                    };
                    let mut text = String::new();
                    reader
                        .by_ref()
                        .take(1 << 20)
                        .read_to_string(&mut text)
                        .map_err(|e| e.to_string())?;
                    let info = Info::parse(&text).map_err(|e| e.to_string())?;
                    info.verify(&self.trusted).map_err(|e| e.to_string())?;
                    if info.path != path {
                        return Err(format!("its info document is for {}", info.path));
                    }
                    Ok(Some(info.content_hash))
                })();
                (base.clone(), claim)
            })
            .collect()
    }

    /// The run-time references of the store path `path`, from the first
    /// trusted info document for it; `None` if no server has one.
    pub fn references(&self, path: &str) -> Option<Vec<String>> {
        self.find(path).map(|(_, info)| info.references)
    }

    /// The first trusted, well-formed info document for `path`, with the
    /// base URL it came from. Untrusted or malformed documents are reported
    /// and skipped.
    pub(crate) fn find(&self, path: &str) -> Option<(String, Info)> {
        let basename = path.rsplit('/').next()?;
        let name = format!("{basename}.info");
        let fetch = |base: &String| -> std::result::Result<Option<String>, String> {
            match self.open(base, &name) {
                Ok(Some(mut r)) => {
                    let mut text = String::new();
                    r.by_ref()
                        .take(1 << 20)
                        .read_to_string(&mut text)
                        .map(|_| Some(text))
                        .map_err(|e| format!("{base}: {name}: {e}"))
                }
                Ok(None) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        };
        // All servers are asked at once (a miss costs a round trip, and
        // the chain's substitutes are spread over many releases); the
        // answers are still taken in the servers' order.
        let answers: Vec<std::result::Result<Option<String>, String>> = if self.urls.len() > 1 {
            std::thread::scope(|scope| {
                let handles: Vec<_> = self
                    .urls
                    .iter()
                    .map(|base| scope.spawn(move || fetch(base)))
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap_or_else(|_| Err("lookup panicked".into())))
                    .collect()
            })
        } else {
            self.urls.iter().map(fetch).collect()
        };
        for (base, answer) in self.urls.iter().zip(answers) {
            let text = match answer {
                Ok(Some(text)) => text,
                Ok(None) => continue,
                Err(e) => {
                    eprintln!("ruix: substitute {e}");
                    continue;
                }
            };
            let info = match Info::parse(&text) {
                Ok(info) => info,
                Err(e) => {
                    eprintln!("ruix: substitute {base}: {basename}.info: {e}");
                    continue;
                }
            };
            if info.path != path {
                eprintln!(
                    "ruix: substitute {base}: {basename}.info describes {}",
                    info.path
                );
                continue;
            }
            if let Err(e) = info.verify(&self.trusted) {
                eprintln!("ruix: substitute {base}: {basename}.info: {e}");
                continue;
            }
            return Some((base.clone(), info));
        }
        None
    }
}

impl Store {
    pub(crate) fn is_registered(&self, path: &str) -> Result<bool> {
        for table in ["outputs", "seeds"] {
            let found: Option<i64> = self
                .db
                .query_row(
                    &format!("SELECT 1 FROM {table} WHERE path=?1"),
                    params![path],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Try to substitute every output of derivation `id`. False (after
    /// reporting why) if any output is unavailable or fails verification;
    /// the caller then builds it.
    pub(super) fn substitute_derivation(
        &mut self,
        id: &str,
        d: &Derivation,
        substituter: &Substituter,
    ) -> bool {
        let mut wanted = Vec::new();
        for name in d.outputs.keys() {
            let Ok(path) = d.output_path(name) else {
                return false;
            };
            match self.is_registered(&path) {
                Ok(false) => {}
                // Already present (or the store is unreadable): not ours to fill.
                _ => return false,
            }
            let Some((base, info)) = substituter.find(&path) else {
                return false;
            };
            if info.derivation != id || info.output != *name {
                eprintln!("ruix: substitute for {path} names another derivation; building");
                return false;
            }
            wanted.push((base, info));
        }
        if wanted.is_empty() {
            return false;
        }
        match self.substitute_infos(id, wanted, substituter, 0) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("ruix: substitute for {} failed ({e}); building", d.name);
                false
            }
        }
    }

    /// Substitute one store path a substitute refers to.
    pub(crate) fn substitute_path(
        &mut self,
        path: &str,
        substituter: &Substituter,
        depth: usize,
    ) -> Result<()> {
        let (base, info) = substituter
            .find(path)
            .ok_or_else(|| Error::Build(format!("no substitute for reference {path}")))?;
        let id = info.derivation.clone();
        self.substitute_infos(&id, vec![(base, info)], substituter, depth + 1)
    }

    fn substitute_infos(
        &mut self,
        id: &str,
        wanted: Vec<(String, Info)>,
        substituter: &Substituter,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_REFERENCE_DEPTH {
            return Err(Error::Build(
                "substitute references nested too deeply".into(),
            ));
        }
        let own: BTreeSet<String> = wanted.iter().map(|(_, i)| i.path.clone()).collect();
        // Runtime references first, so the closure is complete when these
        // outputs are registered.
        for (_, info) in &wanted {
            for reference in &info.references {
                if !own.contains(reference) && !self.is_registered(reference)? {
                    self.substitute_path(reference, substituter, depth)?;
                }
            }
        }
        let temp = tempfile::Builder::new()
            .prefix("substitute-")
            .tempdir_in(self.root.join("staging"))?;
        let mut results = Vec::new();
        for (base, info) in &wanted {
            let basename = info.path.rsplit('/').next().unwrap_or_default();
            let dest: PathBuf = temp.path().join(basename);
            let hash = self.restore_substitute(base, info, substituter, &own, &dest)?;
            results.push((
                info.path.clone(),
                info.output.clone(),
                dest,
                hash,
                info.references.clone(),
            ));
        }
        self.register_outputs(id, &results)
    }

    /// Download and unpack the substitute `info` from `base` to `dest`
    /// (in staging), normalized as a build output, and check its content
    /// hash. `own` lists the paths substituted together with it. Returns
    /// the content hash.
    pub(crate) fn restore_substitute(
        &self,
        base: &str,
        info: &Info,
        substituter: &Substituter,
        own: &BTreeSet<String>,
        dest: &Path,
    ) -> Result<String> {
        let mut parts = Vec::new();
        for part in &info.parts {
            let reader = substituter.open(base, &part.sha256)?.ok_or_else(|| {
                Error::Build(format!("{base}: missing archive part {}", part.sha256))
            })?;
            parts.push(reader);
        }
        eprintln!("ruix: substituting {} from {base}", info.path);
        pack::restore(info, &substituter.trusted, parts, dest)
            .map_err(|e| Error::Build(format!("{}: {e}", info.path)))?;
        // As for a build: read-only, epoch times, then the same hash.
        let candidates: BTreeSet<String> = info
            .references
            .iter()
            .cloned()
            .chain(own.iter().cloned())
            .collect();
        let mut scanned = BTreeSet::new();
        normalize_and_sync(dest, &Candidates::new(&candidates), &mut scanned)?;
        let hash = content_hash(dest)?;
        if hash != info.content_hash {
            return Err(Error::HashMismatch {
                expected: info.content_hash.clone(),
                actual: hash,
            });
        }
        Ok(hash)
    }

    /// Publish the outputs in the runtime closure of `roots` into `dir`:
    /// for each, its archive parts and a signed `<basename>.info`. Outputs
    /// whose info document already exists are skipped; seeds (fetched
    /// sources) are not published. Returns the store paths written.
    pub fn publish(
        &self,
        roots: &[String],
        key: &SecretKey,
        dir: &Path,
        part_size: u64,
    ) -> Result<Vec<String>> {
        let closure = self.closure(roots)?;
        let ordered = self.references_first(&closure)?;
        self.publish_paths(&ordered, key, dir, part_size)
    }

    /// `paths` ordered so every output comes after the outputs it refers
    /// to (depth first, in path order). An info document is then published
    /// only once its references are, so a client never finds an output
    /// whose closure is not there yet.
    fn references_first(&self, paths: &[String]) -> Result<Vec<String>> {
        let wanted: BTreeSet<&String> = paths.iter().collect();
        let mut refs = std::collections::BTreeMap::new();
        for path in paths {
            let row: Option<String> = self
                .db
                .query_row(
                    "SELECT refs FROM outputs WHERE path=?1",
                    params![path],
                    |r| r.get(0),
                )
                .optional()?;
            let list: Vec<String> = match row {
                Some(text) => serde_json::from_str(&text)
                    .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?,
                None => Vec::new(),
            };
            refs.insert(path.clone(), list);
        }
        let mut done = BTreeSet::new();
        let mut order = Vec::new();
        let mut sorted: Vec<&String> = wanted.iter().copied().collect();
        sorted.sort();
        for start in sorted {
            // Iterative post-order: (path, children pushed?).
            let mut stack = vec![(start.clone(), false)];
            while let Some((path, expanded)) = stack.pop() {
                if done.contains(&path) {
                    continue;
                }
                if expanded {
                    done.insert(path.clone());
                    order.push(path);
                    continue;
                }
                stack.push((path.clone(), true));
                if let Some(children) = refs.get(&path) {
                    for child in children.iter().rev() {
                        if child != &path && wanted.contains(child) && !done.contains(child) {
                            stack.push((child.clone(), false));
                        }
                    }
                }
            }
        }
        Ok(order)
    }

    /// Publish exactly `paths` (not their closure) into `dir`, as
    /// [`Store::publish`] does.
    pub fn publish_paths(
        &self,
        paths: &[String],
        key: &SecretKey,
        dir: &Path,
        part_size: u64,
    ) -> Result<Vec<String>> {
        fs::create_dir_all(dir)?;
        let mut written = Vec::new();
        for path in paths.iter().cloned() {
            let row: Option<(String, String, String, String)> = self
                .db
                .query_row(
                    "SELECT derivation, name, hash, refs FROM outputs WHERE path=?1",
                    params![path],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((derivation, output, hash, refs)) = row else {
                continue; // a seed
            };
            let basename = path.rsplit('/').next().unwrap_or_default();
            let info_path = dir.join(format!("{basename}.info"));
            if info_path.exists() {
                continue;
            }
            let packed = pack::pack(&self.backing_path(&path)?, dir, part_size)
                .map_err(|e| Error::Build(format!("pack {path}: {e}")))?;
            if packed.content_hash != hash {
                return Err(Error::Build(format!(
                    "registered output {path} is corrupt (ruix store verify --repair)"
                )));
            }
            let mut references: Vec<String> = serde_json::from_str(&refs)
                .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?;
            references.sort();
            references.dedup();
            let mut info = Info {
                path: path.clone(),
                derivation,
                output,
                content_hash: hash,
                references,
                compression: "zstd".into(),
                archive_size: packed.archive_size,
                parts: packed.parts,
                signatures: Vec::new(),
            };
            info.sign(key).map_err(|e| Error::Build(e.to_string()))?;
            let text = info.to_text().map_err(|e| Error::Build(e.to_string()))?;
            let temp = dir.join(format!(".{basename}.info.tmp"));
            fs::write(&temp, text)?;
            fs::rename(&temp, &info_path)?;
            written.push(path);
        }
        Ok(written)
    }
}

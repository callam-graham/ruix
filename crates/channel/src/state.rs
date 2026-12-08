//! Pull generations: each `ruix pull` that changes a channel records a new
//! lock file `pulls/<n>.json` and points `pulls/current` at it, so a
//! rollback is a switch back to the previous lock. Channel repositories
//! (`repos/`) keep every pinned commit, and `trees/<commit>` holds each
//! commit's exported recipes.
//!
//! ```text
//! <state>/repos/<sha256 of url>/   bare repository, plus authenticated/<intro>
//! <state>/trees/<commit>/          exported recipes
//! <state>/pulls/<n>.json           lock file of generation n
//! <state>/pulls/current -> <n>.json
//! ```

use crate::auth::{self, Introduction};
use crate::config::{Channel, Lock};
use crate::git::Repo;
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct State {
    dir: PathBuf,
    _lock: fs::File,
}

/// The result of updating one channel.
pub struct Updated {
    pub channel: Channel,
    pub authenticated: usize,
}

impl State {
    /// Open (creating) the state directory, holding its lock for the
    /// lifetime of the value.
    pub fn open(dir: &Path) -> Result<Self> {
        for sub in ["repos", "trees", "pulls"] {
            fs::create_dir_all(dir.join(sub))?;
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))?;
        lock.lock()?;
        Ok(Self {
            dir: dir.to_owned(),
            _lock: lock,
        })
    }

    fn repo_dir(&self, url: &str) -> PathBuf {
        let hash = Sha256::digest(url.as_bytes());
        let hex: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join("repos").join(hex)
    }

    pub fn repo(&self, url: &str) -> Result<Repo> {
        Repo::open_or_init(&self.repo_dir(url))
    }

    fn cache_path(&self, url: &str, intro: &Introduction) -> PathBuf {
        self.repo_dir(url).join("authenticated").join(format!(
            "{}-{}",
            intro.commit,
            sanitize(&intro.signer)
        ))
    }

    fn known(&self, url: &str, intro: &Introduction) -> BTreeSet<String> {
        fs::read_to_string(self.cache_path(url, intro))
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    fn remember(&self, url: &str, intro: &Introduction, commits: &[String]) -> Result<()> {
        if commits.is_empty() {
            return Ok(());
        }
        let path = self.cache_path(url, intro);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut known = self.known(url, intro);
        known.extend(commits.iter().cloned());
        let text: String = known.iter().map(|c| format!("{c}\n")).collect();
        write_atomic(&path, text.as_bytes())
    }

    /// Fetch `channel`, authenticate the commit to use (its pinned
    /// `commit`, else its branch head) and export its tree. Unless
    /// `allow_downgrade`, the commit must descend from `previous`.
    pub fn update(
        &self,
        channel: &Channel,
        previous: Option<&str>,
        allow_downgrade: bool,
    ) -> Result<Updated> {
        channel.check()?;
        let repo = self.repo(&channel.url)?;
        let head = repo.fetch(&channel.url, &channel.branch).map_err(|e| {
            Error::Git(format!(
                "channel {}: fetch {}: {e}",
                channel.name, channel.url
            ))
        })?;
        let target = match &channel.commit {
            Some(c) => repo.resolve(c).map_err(|_| {
                Error::Git(format!(
                    "channel {}: commit {c} is not in the history of branch {}",
                    channel.name, channel.branch
                ))
            })?,
            None => head,
        };
        let known = self.known(&channel.url, &channel.introduction);
        let newly = auth::authenticate(&repo, &channel.introduction, &target, &known)
            .map_err(|e| prefix(&channel.name, e))?;
        self.remember(&channel.url, &channel.introduction, &newly)?;
        if let Some(previous) = previous
            && !allow_downgrade
            && previous != target
            && !(repo.has_commit(previous) && repo.is_ancestor(previous, &target)?)
        {
            return Err(Error::Auth(format!(
                "channel {}: commit {target} does not descend from the current commit {previous}; refusing a downgrade (use --allow-downgrades)",
                channel.name
            )));
        }
        repo.pin(&target)?;
        let updated = Channel {
            commit: Some(target),
            ..channel.clone()
        };
        self.tree(&updated)?;
        Ok(Updated {
            channel: updated,
            authenticated: newly.len(),
        })
    }

    /// The exported recipes of a pinned channel, exporting them if needed.
    pub fn tree(&self, channel: &Channel) -> Result<PathBuf> {
        let commit = channel
            .commit
            .as_deref()
            .ok_or_else(|| Error::Config(format!("channel {} is not pinned", channel.name)))?;
        let dest = self.dir.join("trees").join(commit);
        if dest.is_dir() {
            return Ok(dest);
        }
        let repo = self.repo(&channel.url)?;
        if !repo.has_commit(commit) {
            return Err(Error::Git(format!(
                "channel {}: commit {commit} has not been fetched",
                channel.name
            )));
        }
        let stage = self
            .dir
            .join("trees")
            .join(format!(".{commit}.{}", std::process::id()));
        let _ = fs::remove_dir_all(&stage);
        repo.export(commit, &stage)?;
        fs::rename(&stage, &dest)?;
        Ok(dest)
    }

    /// Generation numbers, ascending.
    pub fn generations(&self) -> Result<Vec<u64>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(self.dir.join("pulls"))? {
            let name = entry?.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse().ok())
            {
                out.push(n);
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn current(&self) -> Result<Option<u64>> {
        match fs::read_link(self.dir.join("pulls").join("current")) {
            Ok(target) => Ok(target
                .to_str()
                .and_then(|t| t.strip_suffix(".json"))
                .and_then(|t| t.parse().ok())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load(&self, generation: u64) -> Result<Lock> {
        let path = self.dir.join("pulls").join(format!("{generation}.json"));
        let text = fs::read_to_string(&path)
            .map_err(|e| Error::Config(format!("pull generation {generation}: {e}")))?;
        Lock::parse(&text)
    }

    /// Record `lock` as a new generation and make it current.
    pub fn add(&self, lock: &Lock) -> Result<u64> {
        let n = self.generations()?.last().copied().unwrap_or(0) + 1;
        write_atomic(
            &self.dir.join("pulls").join(format!("{n}.json")),
            lock.to_text().as_bytes(),
        )?;
        self.switch(n)?;
        Ok(n)
    }

    pub fn switch(&self, generation: u64) -> Result<()> {
        self.load(generation)?;
        let pulls = self.dir.join("pulls");
        let tmp = pulls.join(format!(".current.{}", std::process::id()));
        let _ = fs::remove_file(&tmp);
        std::os::unix::fs::symlink(format!("{generation}.json"), &tmp)?;
        fs::rename(&tmp, pulls.join("current"))?;
        Ok(())
    }
}

fn prefix(name: &str, e: Error) -> Error {
    match e {
        Error::Auth(m) => Error::Auth(format!("channel {name}: {m}")),
        other => other,
    }
}

fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::File::open(&tmp)?.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

//! The channel repositories, through the host's `git`: a bare repository
//! per channel URL holds every fetched commit, and commits used by pull
//! generations are pinned under `refs/ruix/` so later fetches keep them.

use crate::{Error, Result};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct Repo {
    dir: PathBuf,
}

/// A full commit ID: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
pub fn is_commit_id(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Repo {
    /// Open the bare repository at `dir`, creating it if needed.
    pub fn open_or_init(dir: &Path) -> Result<Self> {
        let repo = Self {
            dir: dir.to_owned(),
        };
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(dir)?;
            let output = Command::new("git")
                .args(["init", "--bare", "--quiet"])
                .arg(dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .map_err(|e| Error::Git(format!("run git: {e}")))?;
            if !output.status.success() {
                return Err(Error::Git(format!(
                    "git init: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
        }
        Ok(repo)
    }

    fn command(&self) -> Command {
        let mut c = Command::new("git");
        c.arg("--git-dir")
            .arg(&self.dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        let output = self
            .command()
            .args(args)
            .output()
            .map_err(|e| Error::Git(format!("run git: {e}")))?;
        if !output.status.success() {
            return Err(Error::Git(format!(
                "git {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(output.stdout)
    }

    fn text(&self, args: &[&str]) -> Result<String> {
        String::from_utf8(self.run(args)?)
            .map(|s| s.trim().to_owned())
            .map_err(|_| Error::Git("git printed non-UTF-8 output".into()))
    }

    /// Fetch `branch` from `url`; return its commit.
    pub fn fetch(&self, url: &str, branch: &str) -> Result<String> {
        if branch.is_empty() || branch.starts_with('-') || branch.contains("..") {
            return Err(Error::Config(format!("invalid branch {branch:?}")));
        }
        if url.starts_with('-') {
            return Err(Error::Config(format!("invalid URL {url:?}")));
        }
        self.run(&[
            "fetch",
            "--quiet",
            "--no-tags",
            "--force",
            "--",
            url,
            &format!("+refs/heads/{branch}:refs/ruix/fetched"),
        ])?;
        self.resolve("refs/ruix/fetched")
    }

    /// The commit `rev` names, which must be present.
    pub fn resolve(&self, rev: &str) -> Result<String> {
        self.text(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{rev}^{{commit}}"),
        ])
        .map_err(|_| Error::Git(format!("no commit {rev} in the fetched history")))
    }

    pub fn has_commit(&self, id: &str) -> bool {
        is_commit_id(id) && self.resolve(id).is_ok_and(|r| r == id)
    }

    /// Whether `ancestor` is `descendant` or one of its ancestors.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        let status = self
            .command()
            .args(["merge-base", "--is-ancestor", ancestor, descendant])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| Error::Git(format!("run git: {e}")))?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(Error::Git(format!(
                "git merge-base {ancestor} {descendant} failed"
            ))),
        }
    }

    /// Commits reachable from `target` but not from any of `exclude`,
    /// parents first, each with its parents.
    pub fn range(&self, target: &str, exclude: &[String]) -> Result<Vec<(String, Vec<String>)>> {
        let mut args = vec!["rev-list", "--topo-order", "--reverse", "--parents", target];
        if !exclude.is_empty() {
            args.push("--not");
            args.extend(exclude.iter().map(String::as_str));
        }
        Ok(self
            .text(&args)?
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut ids = l.split(' ').map(str::to_owned);
                let id = ids.next().unwrap_or_default();
                (id, ids.collect())
            })
            .collect())
    }

    /// The raw commit object.
    pub fn raw_commit(&self, id: &str) -> Result<Vec<u8>> {
        self.run(&["cat-file", "commit", id])
    }

    /// The contents of `path` at commit `id`, if it is a file there.
    pub fn file_at(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let spec = format!("{id}:{path}");
        let kind = self
            .command()
            .args(["cat-file", "-t", &spec])
            .stderr(Stdio::null())
            .output()
            .map_err(|e| Error::Git(format!("run git: {e}")))?;
        if !kind.status.success() || kind.stdout != b"blob\n" {
            return Ok(None);
        }
        self.run(&["cat-file", "blob", &spec]).map(Some)
    }

    /// Keep commit `id` (and its history) through later fetches.
    pub fn pin(&self, id: &str) -> Result<()> {
        self.run(&["update-ref", &format!("refs/ruix/pinned/{id}"), id])
            .map(drop)
    }

    /// Write the tree of commit `id` to the new directory `dest`.
    pub fn export(&self, id: &str, dest: &Path) -> Result<()> {
        let archive = self.run(&["archive", "--format=tar", id])?;
        let parent = dest
            .parent()
            .ok_or_else(|| Error::Git("export destination needs a parent".into()))?;
        let mut tar = tempfile::NamedTempFile::new_in(parent)?;
        tar.write_all(&archive)?;
        tar.flush()?;
        ruix_source::unpack_archive(tar.path(), dest, ruix_source::ArchiveFormat::Tar)
            .map_err(|e| Error::Git(format!("export {id}: {e}")))
    }
}

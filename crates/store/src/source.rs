//! Verified source imports.
use super::{Error, OriginKind, Result, SeedContent, SeedOrigin, Store, validate_seed_fields};
use ruix_common::Input;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::{
    io::{self, Read},
    time::Duration,
};

const MAX_DOWNLOAD: u64 = 2 * 1024 * 1024 * 1024;

impl Store {
    /// Fetch a verified source into the existing single-file seed store.
    /// Network access occurs here, never in an ordinary derivation sandbox.
    pub fn fetch_source(&mut self, url: &str, expected: &str, name: &str) -> Result<String> {
        self.fetch_source_with(url, expected, name, SeedContent::Unknown)
    }

    /// [`Store::fetch_source`] with a declared content kind for the bytes.
    ///
    /// A `fetched` origin is recorded only after bytes downloaded from `url`
    /// verified against `expected`. Bytes already registered from elsewhere
    /// (e.g. a host import) are downloaded again to establish the URL; only
    /// an earlier verified download from the same URL skips the network.
    pub fn fetch_source_with(
        &mut self,
        url: &str,
        expected: &str,
        name: &str,
        content: SeedContent,
    ) -> Result<String> {
        self.writable()?;
        validate_seed_fields(expected, name)?;
        let parsed =
            reqwest::Url::parse(url).map_err(|e| Error::Source(format!("invalid URL: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(Error::Source(
                "source URL must be HTTP(S) and contain no credentials".into(),
            ));
        }
        let seed = Input::Seed {
            sha256: expected.into(),
            name: name.into(),
        };
        let origin = SeedOrigin {
            kind: OriginKind::Fetched,
            location: parsed.to_string(),
            content,
        };
        let logical = seed.seed_path()?;
        if self.verify_seed(&seed).is_ok() && self.has_fetched_origin(&logical, &origin.location)? {
            if content != SeedContent::Unknown {
                let tx = self.db.transaction()?;
                super::inventory::record_seed_origin(&tx, &logical, &origin)?;
                tx.commit()?;
            }
            return Ok(logical);
        }
        let temp = self.download(parsed)?;
        self.import_seed_from(temp.path(), expected, name, std::slice::from_ref(&origin))
    }

    /// Download `url` into a file in staging, within the download limit.
    pub(crate) fn download(&self, url: reqwest::Url) -> Result<tempfile::NamedTempFile> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| Error::Source(format!("HTTP client: {e}")))?;
        let response = client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| {
                let message = format!("fetch failed: {e}");
                if e.status().is_none_or(transient_status) {
                    Error::SourceTransient(message)
                } else {
                    Error::Source(message)
                }
            })?;
        if response.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
            return Err(Error::Source("source exceeds download limit".into()));
        }
        let mut temp = tempfile::NamedTempFile::new_in(self.root.join("staging"))?;
        let copied = io::copy(&mut response.take(MAX_DOWNLOAD + 1), &mut temp)
            .map_err(|e| Error::SourceTransient(format!("download interrupted: {e}")))?;
        if copied > MAX_DOWNLOAD {
            return Err(Error::Source("source exceeds download limit".into()));
        }
        temp.as_file().sync_all()?;
        Ok(temp)
    }
}

/// HTTP statuses after which the same request may later succeed.
fn transient_status(status: reqwest::StatusCode) -> bool {
    status.is_server_error()
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
}

/// Make a fetched source tree read-only with epoch times, without the
/// reference scan build outputs get (a source tree may mention store
/// paths), and sync it.
fn normalize_tree(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            normalize_tree(&entry?.path())?;
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555))?;
    } else if meta.is_file() {
        let exec = meta.permissions().mode() & 0o111 != 0;
        std::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(if exec { 0o555 } else { 0o444 }),
        )?;
        std::fs::File::open(path)?.sync_all()?;
    }
    super::build::set_epoch_mtime(path)?;
    Ok(())
}

impl Store {
    /// Fetch the Git source `name` (a tree seed): the commit's tree, as
    /// `git archive` exports it, must have the pinned `ruix-tree-v1`
    /// content hash. Uses the host's `git`.
    pub fn fetch_git_source(
        &mut self,
        name: &str,
        sha256: &str,
        git: &ruix_common::GitSource,
        bwrap: &Path,
    ) -> Result<String> {
        self.writable()?;
        validate_seed_fields(sha256, name)?;
        let seed = Input::SeedTree {
            sha256: sha256.into(),
            name: name.into(),
        };
        let logical = seed.seed_path()?;
        if self.verify_seed(&seed).is_ok() {
            return Ok(logical);
        }
        let temp = tempfile::Builder::new()
            .prefix("git-")
            .tempdir_in(self.root.join("staging"))?;
        let repo = temp.path().join("repo");
        let run = |args: &[&std::ffi::OsStr]| -> Result<Vec<u8>> {
            let out = std::process::Command::new("git")
                .args(args)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("HOME", temp.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| Error::Source(format!("run git: {e}")))?;
            if !out.status.success() {
                return Err(Error::SourceTransient(format!(
                    "git {}: {}",
                    args.first()
                        .map(|a| a.to_string_lossy())
                        .unwrap_or_default(),
                    String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
            Ok(out.stdout)
        };
        run(&[
            "init".as_ref(),
            "-q".as_ref(),
            "--bare".as_ref(),
            repo.as_os_str(),
        ])?;
        run(&[
            "-C".as_ref(),
            repo.as_os_str(),
            "fetch".as_ref(),
            "-q".as_ref(),
            "--depth".as_ref(),
            "1".as_ref(),
            git.url.as_ref(),
            git.commit.as_ref(),
        ])?;
        let tar = run(&[
            "-C".as_ref(),
            repo.as_os_str(),
            "archive".as_ref(),
            "--format=tar".as_ref(),
            git.commit.as_ref(),
        ])?;
        let archive = temp.path().join("tree.tar");
        std::fs::write(&archive, tar)?;
        let tree = temp.path().join("tree");
        match &self.settings.unpack_tool {
            Some(tool) => ruix_builder::run_tool_sandboxed(
                bwrap,
                tool,
                &[
                    "unpack-source".into(),
                    "/archive".into(),
                    "/out/tree".into(),
                    "tar".into(),
                ],
                &[(archive.clone(), "/archive".into())],
                (temp.path(), "/out"),
            )
            .map_err(|e| Error::Source(format!("unpack the Git tree: {e}")))?,
            None => ruix_source::unpack_archive(&archive, &tree, ruix_source::ArchiveFormat::Tar)
                .map_err(|e| Error::Source(format!("unpack the Git tree: {e}")))?,
        }
        normalize_tree(&tree)?;
        let actual = super::build::content_hash(&tree)?;
        if actual != sha256 {
            return Err(Error::HashMismatch {
                expected: sha256.into(),
                actual,
            });
        }
        let target = self.backing_path(&logical)?;
        if std::fs::symlink_metadata(&target).is_err() {
            std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(0o755))?;
            std::fs::rename(&tree, &target)?;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o555))?;
            super::build::set_epoch_mtime(&target)?;
            std::fs::File::open(self.root.join("store"))?.sync_all()?;
        }
        let origin = SeedOrigin {
            kind: OriginKind::Fetched,
            location: format!("git+{}#{}", git.url, git.commit),
            content: SeedContent::Source,
        };
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO seeds(path,sha256,name) VALUES (?1,?2,?3)",
            rusqlite::params![logical, sha256, name],
        )?;
        super::inventory::record_seed_origin(&tx, &logical, &origin)?;
        tx.commit()?;
        Ok(logical)
    }
}

//! Verified source imports.
use super::{Error, OriginKind, Result, SeedContent, SeedOrigin, Store, validate_seed_fields};
use ruix_common::Input;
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

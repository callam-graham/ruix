//! Verified source imports.
use super::{Error, OriginKind, Result, SeedOrigin, Store, validate_seed_fields};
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
        };
        if self.verify_seed(&seed).is_ok() {
            // Bytes already present (e.g. host-imported) still gain the URL origin.
            let logical = seed.seed_path()?;
            self.record_seed_origin(&logical, &origin)?;
            return Ok(logical);
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| Error::Source(format!("HTTP client: {e}")))?;
        let response = client
            .get(parsed)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| Error::Source(format!("fetch failed: {e}")))?;
        if response.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
            return Err(Error::Source("source exceeds download limit".into()));
        }
        let mut temp = tempfile::NamedTempFile::new_in(self.root.join("staging"))?;
        let copied = io::copy(&mut response.take(MAX_DOWNLOAD + 1), &mut temp)?;
        if copied > MAX_DOWNLOAD {
            return Err(Error::Source("source exceeds download limit".into()));
        }
        temp.as_file().sync_all()?;
        self.import_seed_from(temp.path(), expected, name, &origin)
    }
}

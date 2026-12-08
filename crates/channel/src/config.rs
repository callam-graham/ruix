//! The configuration file format shared by `channels` and `substitutes`:
//! `[section]` or `[section name]` headers, then `key = value` lines; keys
//! may repeat; `#` starts a comment line.
//!
//! ```text
//! [channel ruix]
//! url = https://github.com/callam-graham/ruix.git
//! branch = main
//! introduction = <commit>
//! signer = SHA256:<base64>
//! ```

use crate::auth::Introduction;
use crate::git::is_commit_id;
use crate::{Error, Result};

#[derive(Debug)]
pub struct Section {
    pub kind: String,
    pub name: Option<String>,
    pub entries: Vec<(String, String)>,
}

impl Section {
    pub fn all(&self, key: &str) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn one(&self, key: &str) -> Result<Option<&str>> {
        let mut values = self.all(key);
        let first = values.next();
        if values.next().is_some() {
            return Err(Error::Config(format!(
                "[{}] sets {key} more than once",
                self.kind
            )));
        }
        Ok(first)
    }
    fn required(&self, key: &str) -> Result<&str> {
        self.one(key)?
            .ok_or_else(|| Error::Config(format!("[{}] needs {key}", self.kind)))
    }
}

pub fn parse_sections(text: &str) -> Result<Vec<Section>> {
    let mut sections: Vec<Section> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let mut words = header.split_whitespace();
            let kind = words.next().unwrap_or_default().to_owned();
            let name = words.next().map(str::to_owned);
            if kind.is_empty() || words.next().is_some() {
                return Err(Error::Config(format!(
                    "line {}: bad header [{header}]",
                    n + 1
                )));
            }
            sections.push(Section {
                kind,
                name,
                entries: Vec::new(),
            });
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| Error::Config(format!("line {}: expected key = value", n + 1)))?;
        let section = sections
            .last_mut()
            .ok_or_else(|| Error::Config(format!("line {}: entry before any [section]", n + 1)))?;
        section
            .entries
            .push((key.trim().to_owned(), value.trim().to_owned()));
    }
    Ok(sections)
}

/// A channel: where its recipes come from and where trust in them starts.
/// `commit` pins it (in lock files and for `time-machine`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Channel {
    pub name: String,
    pub url: String,
    pub branch: String,
    pub introduction: Introduction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(Error::Config(format!("invalid channel name {name:?}")))
    }
}

impl Channel {
    pub fn check(&self) -> Result<()> {
        check_name(&self.name)?;
        if self.url.is_empty() || self.url.starts_with('-') {
            return Err(Error::Config(format!("channel {}: invalid url", self.name)));
        }
        if self.branch.is_empty() || self.branch.starts_with('-') || self.branch.contains("..") {
            return Err(Error::Config(format!(
                "channel {}: invalid branch",
                self.name
            )));
        }
        if !is_commit_id(&self.introduction.commit) {
            return Err(Error::Config(format!(
                "channel {}: introduction must be a full commit ID",
                self.name
            )));
        }
        if !self.introduction.signer.starts_with("SHA256:") {
            return Err(Error::Config(format!(
                "channel {}: signer must be a SHA256: key fingerprint",
                self.name
            )));
        }
        if let Some(c) = &self.commit
            && !is_commit_id(c)
        {
            return Err(Error::Config(format!(
                "channel {}: commit must be a full commit ID",
                self.name
            )));
        }
        Ok(())
    }
}

/// Parse a channels file: its `[channel <name>]` sections.
pub fn parse_channels(text: &str) -> Result<Vec<Channel>> {
    let mut channels: Vec<Channel> = Vec::new();
    for section in parse_sections(text)? {
        if section.kind != "channel" {
            return Err(Error::Config(format!(
                "unknown section [{}] in a channels file",
                section.kind
            )));
        }
        let name = section
            .name
            .clone()
            .ok_or_else(|| Error::Config("[channel] needs a name: [channel <name>]".into()))?;
        for (key, _) in &section.entries {
            if !["url", "branch", "introduction", "signer", "commit"].contains(&key.as_str()) {
                return Err(Error::Config(format!("channel {name}: unknown key {key}")));
            }
        }
        let channel = Channel {
            url: section.required("url")?.to_owned(),
            branch: section.one("branch")?.unwrap_or("main").to_owned(),
            introduction: Introduction {
                commit: section.required("introduction")?.to_owned(),
                signer: section.required("signer")?.to_owned(),
            },
            commit: section.one("commit")?.map(str::to_owned),
            name,
        };
        channel.check()?;
        if channels.iter().any(|c| c.name == channel.name) {
            return Err(Error::Config(format!(
                "channel {} is listed twice",
                channel.name
            )));
        }
        channels.push(channel);
    }
    if channels.is_empty() {
        return Err(Error::Config("no channels are configured".into()));
    }
    Ok(channels)
}

/// The pinned channels of a pull generation, as written to lock files.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Lock {
    pub format: String,
    pub channels: Vec<Channel>,
}

pub const LOCK_FORMAT: &str = "ruix-channels-lock-v1";

impl Lock {
    pub fn new(channels: Vec<Channel>) -> Self {
        Self {
            format: LOCK_FORMAT.into(),
            channels,
        }
    }
    pub fn parse(text: &str) -> Result<Self> {
        let lock: Lock =
            serde_json::from_str(text).map_err(|e| Error::Config(format!("lock file: {e}")))?;
        if lock.format != LOCK_FORMAT {
            return Err(Error::Config(format!(
                "lock file format {} is not {LOCK_FORMAT}",
                lock.format
            )));
        }
        for c in &lock.channels {
            c.check()?;
            if c.commit.is_none() {
                return Err(Error::Config(format!(
                    "lock file channel {} has no commit",
                    c.name
                )));
            }
        }
        Ok(lock)
    }
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).expect("lock serialises") + "\n"
    }
}

/// Channels from a file that is either a lock file (JSON) or a channels file.
pub fn read_channels(text: &str) -> Result<Vec<Channel>> {
    if text.trim_start().starts_with('{') {
        Ok(Lock::parse(text)?.channels)
    } else {
        parse_channels(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTRO: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn channels_files_parse_and_reject_mistakes() {
        let text = format!(
            "# mine\n[channel ruix]\nurl = https://example.org/r.git\nintroduction = {INTRO}\nsigner = SHA256:abc\n"
        );
        let channels = parse_channels(&text).unwrap();
        assert_eq!(channels[0].branch, "main");
        assert_eq!(channels[0].commit, None);
        let lock = Lock::new(vec![Channel {
            commit: Some(INTRO.into()),
            ..channels[0].clone()
        }]);
        assert_eq!(read_channels(&lock.to_text()).unwrap(), lock.channels);
        for bad in [
            text.replace("url", "uri"),
            text.replace("[channel ruix]", "[channel]"),
            text.replace(INTRO, "abc"),
            text.replace("SHA256:abc", "abc"),
            format!("{text}{text}"),
            "url = x\n".into(),
            String::new(),
        ] {
            assert!(parse_channels(&bad).is_err(), "{bad}");
        }
    }
}

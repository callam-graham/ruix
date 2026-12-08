//! Channel authentication, after Guix's (`guix git authenticate`): a
//! channel's history is trusted from its introduction, a commit and the
//! fingerprint of the key that signed it. Each later commit must be signed
//! by a key listed in the `.ruix-authorizations` file of every one of its
//! parents, so only already-authorised people can change who is authorised.
//!
//! `.ruix-authorizations` lists one OpenSSH Ed25519 public key per line
//! (`ssh-ed25519 <base64> [comment]`); `#` starts a comment line. Commits
//! are signed with Git's SSH signing (`gpg.format=ssh`).

use crate::git::Repo;
use crate::sshsig::{self, SshKey};
use crate::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};

pub const AUTHORIZATIONS: &str = ".ruix-authorizations";

/// Where a channel's trusted history starts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Introduction {
    pub commit: String,
    /// `SHA256:<base64>` fingerprint of the key that signed `commit`.
    pub signer: String,
}

/// Parse an authorizations file into keys by fingerprint.
pub fn parse_authorizations(text: &str) -> Result<BTreeMap<String, SshKey>> {
    let mut keys = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = SshKey::parse(line).map_err(|e| Error::Auth(format!("{AUTHORIZATIONS}: {e}")))?;
        keys.insert(key.fingerprint(), key);
    }
    Ok(keys)
}

/// Split a raw commit into the signed payload (the commit without its
/// signature header) and the signature, as `git verify-commit` does.
pub fn split_signature(raw: &[u8]) -> (Vec<u8>, Option<String>) {
    enum State {
        Header,
        Signature,
        Skip,
        Body,
    }
    let text = String::from_utf8_lossy(raw);
    let mut payload = String::new();
    let mut signature: Option<String> = None;
    let mut state = State::Header;
    for line in text.split_inclusive('\n') {
        if !matches!(state, State::Body) {
            if line.starts_with(' ') && matches!(state, State::Signature | State::Skip) {
                if let (State::Signature, Some(s)) = (&state, signature.as_mut()) {
                    s.push_str(&line[1..]);
                }
                continue;
            }
            if line == "\n" {
                state = State::Body;
            } else if let Some(rest) = line.strip_prefix("gpgsig ") {
                // A second signature header is dropped, not trusted.
                state = if signature.is_none() {
                    signature = Some(rest.to_owned());
                    State::Signature
                } else {
                    State::Skip
                };
                continue;
            } else if line.starts_with("gpgsig-sha256 ") {
                state = State::Skip;
                continue;
            } else {
                state = State::Header;
            }
        }
        payload.push_str(line);
    }
    (payload.into_bytes(), signature)
}

struct Checker<'a> {
    repo: &'a Repo,
    authorizations: BTreeMap<String, BTreeMap<String, SshKey>>,
}

impl Checker<'_> {
    fn authorized(&mut self, commit: &str) -> Result<&BTreeMap<String, SshKey>> {
        if !self.authorizations.contains_key(commit) {
            let keys = match self.repo.file_at(commit, AUTHORIZATIONS)? {
                Some(bytes) => parse_authorizations(&String::from_utf8_lossy(&bytes))
                    .map_err(|e| Error::Auth(format!("commit {commit}: {e}")))?,
                None => BTreeMap::new(),
            };
            self.authorizations.insert(commit.to_owned(), keys);
        }
        Ok(&self.authorizations[commit])
    }

    /// The fingerprint of the key that validly signed `commit`.
    fn signer(&self, commit: &str) -> Result<String> {
        let raw = self.repo.raw_commit(commit)?;
        let (payload, signature) = split_signature(&raw);
        let signature =
            signature.ok_or_else(|| Error::Auth(format!("commit {commit} is not signed")))?;
        let key = sshsig::verify(&signature, "git", &payload)
            .map_err(|e| Error::Auth(format!("commit {commit}: {e}")))?;
        Ok(key.fingerprint())
    }
}

/// Authenticate the history from `intro` to `target`. `known` lists
/// commits already authenticated for this introduction (a cache); the
/// result lists the commits newly authenticated.
pub fn authenticate(
    repo: &Repo,
    intro: &Introduction,
    target: &str,
    known: &BTreeSet<String>,
) -> Result<Vec<String>> {
    if !repo.is_ancestor(&intro.commit, target)? {
        return Err(Error::Auth(format!(
            "commit {target} does not descend from the channel introduction {}",
            intro.commit
        )));
    }
    let mut checker = Checker {
        repo,
        authorizations: BTreeMap::new(),
    };
    let mut trusted: BTreeSet<String> = known.clone();
    let mut newly = Vec::new();
    if !trusted.contains(&intro.commit) {
        let signer = checker.signer(&intro.commit)?;
        if signer != intro.signer {
            return Err(Error::Auth(format!(
                "introductory commit {} is signed by {signer}, not {}",
                intro.commit, intro.signer
            )));
        }
        if !checker.authorized(&intro.commit)?.contains_key(&signer) {
            return Err(Error::Auth(format!(
                "introductory commit {} is signed by {signer}, which its {AUTHORIZATIONS} does not list",
                intro.commit
            )));
        }
        trusted.insert(intro.commit.clone());
        newly.push(intro.commit.clone());
    }
    let mut exclude = vec![intro.commit.clone()];
    exclude.extend(known.iter().filter(|c| repo.has_commit(c)).cloned());
    for (commit, parents) in repo.range(target, &exclude)? {
        if parents.is_empty() {
            return Err(Error::Auth(format!(
                "commit {commit} is a root commit outside the channel's introduced history"
            )));
        }
        let signer = checker.signer(&commit)?;
        for parent in &parents {
            if !trusted.contains(parent) {
                return Err(Error::Auth(format!(
                    "commit {commit} has parent {parent}, which does not descend from the channel introduction"
                )));
            }
            if !checker.authorized(parent)?.contains_key(&signer) {
                return Err(Error::Auth(format!(
                    "commit {commit} is signed by {signer}, which is not authorised by its parent {parent}"
                )));
            }
        }
        trusted.insert(commit.clone());
        newly.push(commit);
    }
    Ok(newly)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_header_and_its_continuations_are_removed() {
        let raw = b"tree t\nparent p\nauthor a\ncommitter c\ngpgsig -----BEGIN SSH SIGNATURE-----\n abc\n -----END SSH SIGNATURE-----\nmergetag x\n\nmessage\n gpgsig in body\n";
        let (payload, sig) = split_signature(raw);
        assert_eq!(
            String::from_utf8(payload).unwrap(),
            "tree t\nparent p\nauthor a\ncommitter c\nmergetag x\n\nmessage\n gpgsig in body\n"
        );
        assert_eq!(
            sig.unwrap(),
            "-----BEGIN SSH SIGNATURE-----\nabc\n-----END SSH SIGNATURE-----\n"
        );
        let (_, none) = split_signature(b"tree t\n\nmsg\n");
        assert!(none.is_none());
    }

    #[test]
    fn authorizations_accept_only_ed25519_keys() {
        assert!(parse_authorizations("# none\n\n").unwrap().is_empty());
        assert!(parse_authorizations("ssh-rsa AAAA x\n").is_err());
    }
}

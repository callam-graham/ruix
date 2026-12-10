//! Channel authentication, after Guix's (`guix git authenticate`): a
//! channel's history is trusted from its introduction, a commit and the
//! fingerprint of the key that signed it. Each later commit must be signed
//! by a key listed in the `.ruix-authorizations` file of every one of its
//! parents, so only already-authorised people can change who is authorised.
//!
//! `.ruix-authorizations` lists one OpenSSH public key per line
//! (`ssh-mldsa44-ed25519 <base64> [comment]`, OpenSSH 10.6's hybrid
//! post-quantum keys, or `ssh-ed25519`); `#` starts a comment line.
//! Commits are signed with Git's SSH signing (`gpg.format=ssh`). A channel
//! whose introduction is signed by a hybrid key accepts only hybrid
//! signatures after it, so classical keys cannot sign its history even
//! if they are still listed.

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

    /// The key that validly signed `commit`.
    fn signer(&self, commit: &str) -> Result<SshKey> {
        let raw = self.repo.raw_commit(commit)?;
        let (payload, signature) = split_signature(&raw);
        let signature =
            signature.ok_or_else(|| Error::Auth(format!("commit {commit} is not signed")))?;
        sshsig::verify(&signature, "git", &payload)
            .map_err(|e| Error::Auth(format!("commit {commit}: {e}")))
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
    // A channel introduced by a post-quantum key accepts only
    // post-quantum signatures after it.
    let post_quantum = checker.signer(&intro.commit)?.is_post_quantum();
    if !trusted.contains(&intro.commit) {
        let signer = checker.signer(&intro.commit)?.fingerprint();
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
        let key = checker.signer(&commit)?;
        if post_quantum && !key.is_post_quantum() {
            return Err(Error::Auth(format!(
                "commit {commit} has a classical signature, but the channel was introduced with a post-quantum key"
            )));
        }
        let signer = key.fingerprint();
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
    fn authorizations_accept_only_hybrid_and_ed25519_keys() {
        assert!(parse_authorizations("# none\n\n").unwrap().is_empty());
        assert!(parse_authorizations("ssh-rsa AAAA x\n").is_err());
        let hybrid = include_str!("../tests/data/mldsa44-ed25519.pub");
        let keys = parse_authorizations(hybrid).unwrap();
        assert!(keys.values().all(|k| k.is_post_quantum()));
    }

    /// Write a commit signed by `key` into the bare repository at `dir`.
    fn commit(
        dir: &std::path::Path,
        parent: Option<&str>,
        authorizations: &str,
        key: &crate::sshsig::tests::TestKey,
        message: &str,
    ) -> String {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let git = |args: &[&str], input: &[u8]| -> String {
            let mut child = Command::new("git")
                .arg("--git-dir")
                .arg(dir)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(input).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let blob = git(&["hash-object", "-w", "--stdin"], authorizations.as_bytes());
        let tree = git(
            &["mktree"],
            format!("100644 blob {blob}\t{AUTHORIZATIONS}\n").as_bytes(),
        );
        let mut payload = format!("tree {tree}\n");
        if let Some(p) = parent {
            payload.push_str(&format!("parent {p}\n"));
        }
        payload.push_str("author T <t@example.org> 1 +0000\ncommitter T <t@example.org> 1 +0000\n");
        let body = format!("\n{message}\n");
        let signature =
            crate::sshsig::tests::sign_with(key, "git", format!("{payload}{body}").as_bytes());
        let mut lines = signature.trim_end().lines();
        let mut header = format!("gpgsig {}\n", lines.next().unwrap());
        for line in lines {
            header.push_str(&format!(" {line}\n"));
        }
        git(
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            format!("{payload}{header}{body}").as_bytes(),
        )
    }

    #[test]
    fn a_post_quantum_channel_refuses_classical_signatures() {
        use crate::sshsig::tests::TestKey;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("repo.git");
        let repo = Repo::open_or_init(&dir).unwrap();
        let hybrid = TestKey::Hybrid(
            ruix_crypto::SecretKey::generate(ruix_crypto::Variant::MlDsa44Ed25519).unwrap(),
        );
        let classical = TestKey::Ed25519(ed25519_dalek::SigningKey::from_bytes(&[9; 32]));
        // Both keys are authorised, but the channel is introduced by the
        // hybrid one.
        let both = format!(
            "{} pq\n{} classical\n",
            hybrid.public().to_openssh(),
            classical.public().to_openssh()
        );
        let intro = commit(&dir, None, &both, &hybrid, "introduction");
        let introduction = Introduction {
            commit: intro.clone(),
            signer: hybrid.public().fingerprint(),
        };
        let good = commit(&dir, Some(&intro), &both, &hybrid, "hybrid");
        let newly = authenticate(&repo, &introduction, &good, &BTreeSet::new()).unwrap();
        assert_eq!(newly, vec![intro.clone(), good.clone()]);
        let bad = commit(&dir, Some(&good), &both, &classical, "classical");
        let err = authenticate(&repo, &introduction, &bad, &BTreeSet::new()).unwrap_err();
        assert!(err.to_string().contains("classical signature"), "{err}");

        // A channel introduced by the classical key still accepts it.
        let old_intro = commit(&dir, None, &both, &classical, "old introduction");
        let old = Introduction {
            commit: old_intro.clone(),
            signer: classical.public().fingerprint(),
        };
        let next = commit(&dir, Some(&old_intro), &both, &classical, "classical");
        authenticate(&repo, &old, &next, &BTreeSet::new()).unwrap();
    }
}

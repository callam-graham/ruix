//! Phase 9: channels. Real Git repositories with commits signed by
//! `ssh-keygen` keys (Git's `gpg.format=ssh`), pulled into separate state
//! directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct Key {
    path: PathBuf,
    public: String,
    fingerprint: String,
}

fn keygen(dir: &Path, name: &str) -> Key {
    let path = dir.join(name);
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(&path)
        .status()
        .expect("ssh-keygen is needed for the channel tests");
    assert!(status.success());
    let public = fs::read_to_string(path.with_extension("pub"))
        .unwrap()
        .trim()
        .to_owned();
    let listed = Command::new("ssh-keygen")
        .args(["-l", "-E", "sha256", "-f"])
        .arg(path.with_extension("pub"))
        .output()
        .unwrap();
    let fingerprint = String::from_utf8(listed.stdout)
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    Key {
        path,
        public,
        fingerprint,
    }
}

/// A channel repository being written.
struct Upstream {
    work: PathBuf,
}

impl Upstream {
    fn new(dir: &Path) -> Self {
        let work = dir.join("upstream");
        fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        git(&work, &["config", "user.name", "Test"]);
        git(&work, &["config", "user.email", "test@example.invalid"]);
        git(&work, &["config", "gpg.format", "ssh"]);
        Self { work }
    }

    fn write(&self, recipe_hash: &str, authorized: &[&Key]) {
        let lib = self.work.join("scheme/lib");
        fs::create_dir_all(&lib).unwrap();
        fs::create_dir_all(self.work.join("scheme/chains")).unwrap();
        fs::write(
            lib.join("widget.scm"),
            r#"(define (pinned name hash)
                 (declarations (source (string-append name ".tar") hash (list "https://example.invalid/w.tar") "source")
                               (unpack (string-append name "-tree") "x86_64-unknown-linux-gnu" (string-append name ".tar") "tar")))"#,
        )
        .unwrap();
        fs::write(
            self.work.join("scheme/chains/widget.scm"),
            format!(
                r#"(import "../lib/widget.scm") (module (pinned "widget" "{recipe_hash}") (root "widget-tree" "out"))"#
            ),
        )
        .unwrap();
        let keys: String = authorized
            .iter()
            .map(|k| format!("{}\n", k.public))
            .collect();
        fs::write(
            self.work.join(".ruix-authorizations"),
            format!("# who may sign\n{keys}"),
        )
        .unwrap();
    }

    /// Commit everything, signed by `key` (or unsigned); return the commit.
    fn commit(&self, message: &str, key: Option<&Key>) -> String {
        git(&self.work, &["add", "-A"]);
        let mut args = vec!["commit", "-q", "--allow-empty", "-m", message];
        let signing;
        match key {
            Some(k) => {
                signing = format!("user.signingkey={}", k.path.display());
                args.splice(0..0, ["-c", signing.as_str()]);
                args.push("-S");
            }
            None => args.push("--no-gpg-sign"),
        }
        git(&self.work, &args);
        git(&self.work, &["rev-parse", "HEAD"])
    }

    fn reset(&self, commit: &str) {
        git(&self.work, &["reset", "-q", "--hard", commit]);
    }
}

/// One machine: its own configuration and state directories.
struct Machine {
    config: PathBuf,
    state: PathBuf,
}

impl Machine {
    fn new(dir: &Path, name: &str, url: &str, intro: &str, signer: &str) -> Self {
        let config = dir.join(name).join("config");
        let state = dir.join(name).join("state");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("channels"),
            format!(
                "[channel widgets]\nurl = {url}\nbranch = main\nintroduction = {intro}\nsigner = {signer}\n"
            ),
        )
        .unwrap();
        Self { config, state }
    }

    fn ruix(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(args)
            .env("RUIX_CONFIG_DIR", &self.config)
            .env("RUIX_STATE_DIR", &self.state)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.ruix(args);
        assert!(
            out.status.success(),
            "ruix {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn refused(&self, args: &[&str], reason: &str) {
        let out = self.ruix(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "ruix {args:?} succeeded");
        assert!(stderr.contains(reason), "ruix {args:?}: {stderr}");
    }

    fn eval(&self) -> String {
        self.ok(&["eval", "--channel", "widgets", "scheme/chains/widget.scm"])
    }

    fn commit(&self) -> String {
        let lock: serde_json::Value =
            serde_json::from_str(&self.ok(&["describe", "--format", "lock"])).unwrap();
        lock["channels"][0]["commit"].as_str().unwrap().to_owned()
    }
}

#[test]
fn two_machines_on_the_same_commit_evaluate_identical_derivations() {
    let dir = tempfile::tempdir().unwrap();
    let alice = keygen(dir.path(), "alice");
    let upstream = Upstream::new(dir.path());
    upstream.write(H1, &[&alice]);
    let intro = upstream.commit("introduce the channel", Some(&alice));
    let path = upstream.work.to_str().unwrap().to_owned();
    let a = Machine::new(dir.path(), "a", &path, &intro, &alice.fingerprint);
    let b = Machine::new(
        dir.path(),
        "b",
        &format!("file://{path}"),
        &intro,
        &alice.fingerprint,
    );
    assert!(a.ok(&["pull"]).contains("pull generation 1"));
    assert!(b.ok(&["pull"]).contains("pull generation 1"));
    assert_eq!(a.commit(), intro);
    assert_eq!(b.commit(), intro);
    let from_a = a.eval();
    assert_eq!(from_a, b.eval());
    assert!(from_a.contains(H1));
    // ... and the same as evaluating the checkout itself.
    let direct = a.ok(&[
        "eval",
        upstream
            .work
            .join("scheme/chains/widget.scm")
            .to_str()
            .unwrap(),
    ]);
    assert_eq!(from_a, direct);
    assert!(a.ok(&["pull"]).contains("nothing to pull"));
    a.ok(&["check-recipes", "--channel", "widgets"]);
    a.refused(
        &["eval", "--channel", "gadgets", "scheme/chains/widget.scm"],
        "no channel named gadgets",
    );
}

#[test]
fn unauthorised_commits_and_downgrades_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let alice = keygen(dir.path(), "alice");
    let bob = keygen(dir.path(), "bob");
    let mallory = keygen(dir.path(), "mallory");
    let upstream = Upstream::new(dir.path());
    upstream.write(H1, &[&alice]);
    let intro = upstream.commit("introduce", Some(&alice));
    let path = upstream.work.to_str().unwrap();
    let m = Machine::new(dir.path(), "m", path, &intro, &alice.fingerprint);
    m.ok(&["pull"]);

    // Unsigned.
    upstream.write(H2, &[&alice]);
    upstream.commit("unsigned", None);
    m.refused(&["pull"], "is not signed");
    // Signed by a key the parent does not authorise.
    upstream.reset(&intro);
    upstream.write(H2, &[&alice]);
    upstream.commit("by mallory", Some(&mallory));
    m.refused(&["pull"], "not authorised by its parent");
    // Mallory cannot authorise herself in the same commit.
    upstream.reset(&intro);
    upstream.write(H2, &[&alice, &mallory]);
    upstream.commit("mallory adds herself", Some(&mallory));
    m.refused(&["pull"], "not authorised by its parent");
    // A signed commit altered afterwards: same signature, different content.
    upstream.reset(&intro);
    upstream.write(H2, &[&alice]);
    let signed = upstream.commit("by alice", Some(&alice));
    let raw = git(&upstream.work, &["cat-file", "commit", &signed]);
    let forged_object = raw.replace("by alice", "by alice, honestly") + "\n";
    let forged_file = dir.path().join("forged");
    fs::write(&forged_file, forged_object).unwrap();
    let forged = git(
        &upstream.work,
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            forged_file.to_str().unwrap(),
        ],
    );
    upstream.reset(&forged);
    m.refused(&["pull"], "signature does not verify");
    // None of the refusals changed the current generation.
    assert_eq!(m.commit(), intro);
    assert!(m.eval().contains(H1));

    // Alice authorises Bob; Bob's next commit is accepted.
    upstream.reset(&intro);
    upstream.write(H1, &[&alice, &bob]);
    upstream.commit("authorise bob", Some(&alice));
    upstream.write(H2, &[&alice, &bob]);
    let by_bob = upstream.commit("by bob", Some(&bob));
    m.ok(&["pull"]);
    assert_eq!(m.commit(), by_bob);
    assert!(m.eval().contains(H2));

    // Moving the branch back is a downgrade.
    upstream.reset(&intro);
    m.refused(&["pull"], "refusing a downgrade");
    m.ok(&["pull", "--allow-downgrades"]);
    assert_eq!(m.commit(), intro);

    // The introduction names the signer of its commit.
    let wrong = Machine::new(dir.path(), "w", path, &intro, &bob.fingerprint);
    wrong.refused(&["pull"], "introductory commit");
    // A commit outside the introduced history cannot be pinned.
    upstream.reset(&by_bob);
    let orphan_dir = dir.path().join("orphan");
    let orphan = Upstream::new(&orphan_dir);
    fs::write(orphan.work.join("side.txt"), "unrelated\n").unwrap();
    let orphan_commit = orphan.commit("unrelated", Some(&alice));
    git(
        &upstream.work,
        &["fetch", "-q", orphan.work.to_str().unwrap(), "main:side"],
    );
    git(&upstream.work, &["checkout", "-q", "side"]);
    git(
        &upstream.work,
        &[
            "-c",
            &format!("user.signingkey={}", alice.path.display()),
            "merge",
            "-q",
            "-S",
            "--allow-unrelated-histories",
            "-m",
            "merge unrelated",
            "main",
        ],
    );
    git(&upstream.work, &["branch", "-q", "-f", "main", "side"]);
    git(&upstream.work, &["checkout", "-q", "main"]);
    let merged = git(&upstream.work, &["rev-parse", "HEAD"]);
    assert_ne!(merged, orphan_commit);
    m.refused(&["pull"], "outside the channel's introduced history");
}

#[test]
fn rollback_and_time_machine_restore_earlier_recipes() {
    let dir = tempfile::tempdir().unwrap();
    let alice = keygen(dir.path(), "alice");
    let upstream = Upstream::new(dir.path());
    upstream.write(H1, &[&alice]);
    let first = upstream.commit("first", Some(&alice));
    let m = Machine::new(
        dir.path(),
        "m",
        upstream.work.to_str().unwrap(),
        &first,
        &alice.fingerprint,
    );
    m.ok(&["pull"]);
    upstream.write(H2, &[&alice]);
    let second = upstream.commit("second", Some(&alice));
    assert!(m.ok(&["pull"]).contains("pull generation 2"));
    assert!(m.eval().contains(H2));

    // An older commit, without changing the current generation.
    let old = m.ok(&[
        "time-machine",
        "--commit",
        &format!("widgets={first}"),
        "--",
        "eval",
        "scheme/chains/widget.scm",
    ]);
    assert!(old.contains(H1) && !old.contains(H2));
    assert_eq!(m.commit(), second);

    let rolled = m.ok(&["pull", "--rollback"]);
    assert!(rolled.contains("switched from generation 2 to 1"));
    assert_eq!(m.commit(), first);
    assert!(m.eval().contains(H1));
    let listed = m.ok(&["pull", "--list-generations"]);
    assert!(listed.contains("generation 1 (current)") && listed.contains("generation 2\n"));
    m.refused(&["pull", "--rollback"], "oldest pull generation");
    m.ok(&["pull", "--switch-generation", "2"]);
    assert!(m.eval().contains(H2));
    // A pinned lock file from describe reproduces generation 1 elsewhere.
    let lock = m.ok(&["describe", "--format", "lock", "--generation", "1"]);
    let lock_file = dir.path().join("pinned.json");
    fs::write(&lock_file, lock).unwrap();
    let elsewhere = m.ok(&[
        "time-machine",
        "--channels",
        lock_file.to_str().unwrap(),
        "--",
        "eval",
        "--channel",
        "widgets",
        "scheme/chains/widget.scm",
    ]);
    assert_eq!(elsewhere, old);
}

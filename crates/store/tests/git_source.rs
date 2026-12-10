//! Phase 14: a Git source is a tree seed whose hash is the ruix-tree-v1
//! content hash of the commit's tree.
use ruix_common::{GitSource, Input};
use ruix_store::Store;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.org")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.org")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_git_commit_becomes_a_verified_tree_seed() {
    let temp = tempfile::tempdir().unwrap();
    let work = temp.path().join("work");
    fs::create_dir(&work).unwrap();
    git(&work, &["init", "-q"]);
    fs::create_dir(work.join("bin")).unwrap();
    fs::write(work.join("bin/run"), "#!/bin/sh\necho hi\n").unwrap();
    fs::set_permissions(work.join("bin/run"), fs::Permissions::from_mode(0o755)).unwrap();
    // Source trees may mention store paths; that is not a reference.
    fs::write(
        work.join("README"),
        format!("see /ruix/store/{}-thing\n", "a".repeat(52)),
    )
    .unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "one"]);
    let commit = git(&work, &["rev-parse", "HEAD"]);
    let source = GitSource {
        url: format!("file://{}", work.display()),
        commit: commit.clone(),
    };
    let bwrap = Path::new("/usr/bin/bwrap");
    let mut store = Store::open(temp.path().join("store")).unwrap();
    // A wrong pin is refused and says what the tree hashes to.
    let err = store
        .fetch_git_source("src", &"0".repeat(64), &source, bwrap)
        .unwrap_err()
        .to_string();
    let actual = err
        .split("got ")
        .nth(1)
        .expect("hash mismatch")
        .trim()
        .to_owned();
    let logical = store
        .fetch_git_source("src", &actual, &source, bwrap)
        .unwrap();
    let seed = Input::SeedTree {
        sha256: actual.clone(),
        name: "src".into(),
    };
    assert_eq!(logical, seed.seed_path().unwrap());
    let path = store.verify_seed(&seed).unwrap();
    assert!(
        path.join("bin/run")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o111
            != 0
    );
    assert!(!path.join(".git").exists());
    // Fetching again reuses it; verification finds it intact.
    store
        .fetch_git_source("src", &actual, &source, bwrap)
        .unwrap();
    assert!(store.verify_store(None).unwrap().corrupt.is_empty());
}

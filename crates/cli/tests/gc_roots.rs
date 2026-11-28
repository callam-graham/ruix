//! `ruix gc` refuses rootless stores, supports dry runs, and keeps user roots.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn ruix(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .output()
        .unwrap()
}
fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn p(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn gc_requires_roots_and_dry_run_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let file = dir.path().join("seed");
    fs::write(&file, b"keep me").unwrap();
    let hash = ruix_common::sha256(b"keep me");
    let other = dir.path().join("other");
    fs::write(&other, b"drop me").unwrap();
    let other_hash = ruix_common::sha256(b"drop me");
    let kept = ok(ruix(&[
        "import-seed",
        p(&file),
        &hash,
        "keep",
        "--kind",
        "binary",
        "--store",
        p(&store),
    ]));
    let kept = kept.trim().to_string();
    ok(ruix(&[
        "import-seed",
        p(&other),
        &other_hash,
        "drop",
        "--store",
        p(&store),
    ]));

    // No generation or user roots: gc refuses instead of collecting everything.
    let refused = ruix(&["gc", "--store", p(&store)]);
    assert!(!refused.status.success());

    ok(ruix(&["root", "add", "keep", &kept, "--store", p(&store)]));
    let listed = ok(ruix(&["root", "list", "--store", p(&store)]));
    assert!(listed.contains(&kept), "{listed}");

    let before = ok(ruix(&[
        "seeds",
        "--inventory",
        "--json",
        "--store",
        p(&store),
    ]));
    let planned = ok(ruix(&["gc", "--dry-run", "--store", p(&store)]));
    assert!(!planned.contains(&kept), "{planned}");
    let after = ok(ruix(&[
        "seeds",
        "--inventory",
        "--json",
        "--store",
        p(&store),
    ]));
    assert_eq!(before, after, "dry run must not change the store");
    assert!(before.contains("\"content\": \"binary\""), "{before}");

    let bad_kind = ruix(&[
        "import-seed",
        p(&file),
        &hash,
        "keep",
        "--kind",
        "weird",
        "--store",
        p(&store),
    ]);
    assert!(!bad_kind.status.success());
}

#[test]
fn seeds_inventory_does_not_create_a_store() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("absent");
    let out = ruix(&["seeds", "--inventory", "--store", p(&missing)]);
    assert!(!out.status.success());
    assert!(!missing.exists());
}

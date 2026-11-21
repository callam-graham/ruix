use std::{fs, os::unix::fs::symlink, process::Command};

#[test]
fn profile_tree_accepts_declared_files_and_rejects_escaping_links() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input");
    fs::create_dir_all(input.join("bin")).unwrap();
    fs::write(input.join("bin/tool"), b"tool").unwrap();
    let out = dir.path().join("out");
    assert!(
        Command::new(env!("CARGO_BIN_EXE_ruix-profile-tree"))
            .env("RUIX_INPUT_737263", &input)
            .env("RUIX_OUTPUT_6F7574", &out)
            .args(["bin/tool", "src/bin/tool"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(fs::read(out.join("bin/tool")).unwrap(), b"tool");
    symlink("/etc/passwd", input.join("escape")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ruix-profile-tree"))
        .env("RUIX_INPUT_737263", &input)
        .env("RUIX_OUTPUT_6F7574", dir.path().join("bad"))
        .args(["bin/escape", "src/escape"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}

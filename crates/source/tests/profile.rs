use std::{fs, process::Command};

#[test]
fn profile_links_declared_inputs_and_rejects_escaping_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("busybox");
    fs::write(&input, b"test").unwrap();
    let output = dir.path().join("profile");
    let status = Command::new(env!("CARGO_BIN_EXE_ruix-profile"))
        .env("RUIX_OUTPUT_6F7574", &output)
        .env("RUIX_INPUT_746F6F6C", &input)
        .args(["bin/sh", "tool"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read_link(output.join("bin/sh")).unwrap(), input);

    let bad_output = dir.path().join("bad");
    let status = Command::new(env!("CARGO_BIN_EXE_ruix-profile"))
        .env("RUIX_OUTPUT_6F7574", &bad_output)
        .env("RUIX_INPUT_746F6F6C", &input)
        .args(["../escape", "tool"])
        .status()
        .unwrap();
    assert!(!status.success());
    assert!(!dir.path().join("escape").exists());

    // A pre-existing destination cannot be replaced silently.
    let duplicate = dir.path().join("duplicate");
    let status = Command::new(env!("CARGO_BIN_EXE_ruix-profile"))
        .env("RUIX_OUTPUT_6F7574", &duplicate)
        .env("RUIX_INPUT_746F6F6C", &input)
        .args(["out", "tool", "out", "tool"])
        .status()
        .unwrap();
    assert!(!status.success());
    let external = dir.path().join("external");
    fs::create_dir(&external).unwrap();
    let escape_output = dir.path().join("escape-profile");
    let status = Command::new(env!("CARGO_BIN_EXE_ruix-profile"))
        .env("RUIX_OUTPUT_6F7574", &escape_output)
        .env("RUIX_INPUT_746F6F6C", &external)
        .args(["link", "tool", "link/escaped", "tool"])
        .status()
        .unwrap();
    assert!(!status.success());
    assert!(!external.join("escaped").exists());
}

use std::{fs, path::Path, process::Command};

#[test]
fn unpack_builder_runs_as_an_offline_derivation() {
    // This separate static seed is deliberately supplied by the developer;
    // the normal workspace build produces dynamically linked host binaries.
    let Some(helper) = std::env::var_os("RUIX_SOURCE_HELPER") else {
        eprintln!("RUIX_SOURCE_HELPER not set; static unpack derivation demonstration not run");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("source.tar");
    let mut tar = tar::Builder::new(fs::File::create(&archive).unwrap());
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(7);
    header.set_cksum();
    tar.append_data(&mut header, "source/file", &b"fixture"[..])
        .unwrap();
    tar.finish().unwrap();
    let helper_hash = ruix_common::sha256(&fs::read(&helper).unwrap());
    let archive_hash = ruix_common::sha256(&fs::read(&archive).unwrap());
    let module = temp.path().join("package.scm");
    fs::write(&module, format!("(module (origin \"helper\" \"{helper_hash}\") (origin \"src\" \"{archive_hash}\") (unpack-source \"source\" \"x86_64-unknown-linux-gnu\" \"helper\" \"src\" \"tar\") (root \"source\" \"out\"))")).unwrap();
    let store = temp.path().join("store");
    let cli = env!("CARGO_BIN_EXE_ruix");
    for (path, hash, name) in [
        (Path::new(&helper), &helper_hash, "helper"),
        (&archive, &archive_hash, "src"),
    ] {
        let out = Command::new(cli)
            .args([
                "import-seed",
                path.to_str().unwrap(),
                hash,
                name,
                "--store",
                store.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let output = Command::new(cli)
        .args([
            "build",
            module.to_str().unwrap(),
            "--store",
            store.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = String::from_utf8(output.stdout).unwrap();
    let path = store
        .join("store")
        .join(root.trim().strip_prefix("/ruix/store/").unwrap())
        .join("source/file");
    assert_eq!(fs::read(path).unwrap(), b"fixture");
}

#[test]
fn declared_host_runtime_can_execute_dynamic_tool_offline() {
    let (Some(unpacker), Some(runner)) = (
        std::env::var_os("RUIX_SOURCE_HELPER"),
        std::env::var_os("RUIX_RUN_HELPER"),
    ) else {
        eprintln!("static helpers not supplied; GNU runtime demonstration not run");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("store");
    let tool_archive = temp.path().join("tool.tar");
    let libs_archive = temp.path().join("libs.tar");
    fn archive(src: &str, entry: &str, destination: &Path, mode: u32) {
        let bytes = fs::read(src).unwrap();
        let mut tar = tar::Builder::new(fs::File::create(destination).unwrap());
        let mut header = tar::Header::new_gnu();
        header.set_mode(mode);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, entry, bytes.as_slice())
            .unwrap();
        tar.finish().unwrap();
    }
    archive("/bin/echo", "bin/echo", &tool_archive, 0o755);
    archive(
        "/lib/x86_64-linux-gnu/libc.so.6",
        "libc.so.6",
        &libs_archive,
        0o644,
    );
    let loader = Path::new("/lib64/ld-linux-x86-64.so.2");
    let cli = env!("CARGO_BIN_EXE_ruix");
    let mut origins = String::new();
    for (name, path) in [
        ("unpacker", Path::new(&unpacker)),
        ("runner", Path::new(&runner)),
        ("loader", loader),
        ("tool-archive", tool_archive.as_path()),
        ("libs-archive", libs_archive.as_path()),
    ] {
        let hash = ruix_common::sha256(&fs::read(path).unwrap());
        origins.push_str(&format!("(origin \"{name}\" \"{hash}\")"));
        let out = Command::new(cli)
            .args([
                "import-seed",
                path.to_str().unwrap(),
                &hash,
                name,
                "--store",
                store.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let prefix = format!(
        "(module {origins} (unpack-source \"tool-tree\" \"x86_64-unknown-linux-gnu\" \"unpacker\" \"tool-archive\" \"tar\") (unpack-source \"lib-tree\" \"x86_64-unknown-linux-gnu\" \"unpacker\" \"libs-archive\" \"tar\")"
    );
    let recipe = |mounts: &str| {
        format!(
            "{prefix} (package \"echo-check\" \"x86_64-unknown-linux-gnu\" (derivation-with-mounts \"runner\" \"self\" (list \"bin/echo\" \"hello\") (list (environment \"LD_LIBRARY_PATH\" \"/lib/x86_64-linux-gnu\")) (list (seed-input \"runner\" \"runner\") (seed-input \"loader\" \"loader\") (package-input \"tool\" \"tool-tree\" \"out\") (package-input \"libs\" \"lib-tree\" \"out\")) (list (ordinary-output \"out\")) {mounts})) (root \"echo-check\" \"out\"))"
        )
    };
    let module = temp.path().join("runtime.scm");
    fs::write(&module, recipe("(list)")).unwrap();
    let absent = Command::new(cli)
        .args([
            "build",
            module.to_str().unwrap(),
            "--store",
            store.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!absent.status.success());
    fs::write(&module,recipe("(list (runtime-mount \"/lib64/ld-linux-x86-64.so.2\" \"loader\" \"self\") (runtime-mount \"/lib/x86_64-linux-gnu\" \"libs\" \"self\"))")).unwrap();
    let out = Command::new(cli)
        .args([
            "build",
            module.to_str().unwrap(),
            "--store",
            store.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let root = String::from_utf8(out.stdout).unwrap();
    let path = store
        .join("store")
        .join(root.trim().strip_prefix("/ruix/store/").unwrap());
    assert_eq!(fs::read(path).unwrap(), b"hello\n");
}

#[test]
fn declared_musl_shell_is_available_to_build_tools() {
    let (Some(unpacker), Some(runner), Some(busybox), Some(loader)) = (
        std::env::var_os("RUIX_SOURCE_HELPER"),
        std::env::var_os("RUIX_RUN_HELPER"),
        std::env::var_os("RUIX_BUSYBOX"),
        std::env::var_os("RUIX_MUSL_LOADER"),
    ) else {
        eprintln!("bootstrap inputs not supplied; musl shell demonstration not run");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("store");
    let tool_archive = temp.path().join("tool.tar");
    let bytes = fs::read(&busybox).unwrap();
    let mut tar = tar::Builder::new(fs::File::create(&tool_archive).unwrap());
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o755);
    header.set_size(bytes.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, "bin/sh", bytes.as_slice())
        .unwrap();
    tar.finish().unwrap();
    let cli = env!("CARGO_BIN_EXE_ruix");
    let mut origins = String::new();
    for (name, path) in [
        ("unpacker", Path::new(&unpacker)),
        ("runner", Path::new(&runner)),
        ("busybox", Path::new(&busybox)),
        ("loader", Path::new(&loader)),
        ("tool-archive", tool_archive.as_path()),
    ] {
        let hash = ruix_common::sha256(&fs::read(path).unwrap());
        origins.push_str(&format!("(origin \"{name}\" \"{hash}\")"));
        let result = Command::new(cli)
            .args([
                "import-seed",
                path.to_str().unwrap(),
                &hash,
                name,
                "--store",
                store.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let module = temp.path().join("shell.scm");
    fs::write(
        &module,
        format!(
            r#"(module {origins}
      (unpack-source "tool-tree" "x86_64-unknown-linux-gnu" "unpacker" "tool-archive" "tar")
      (package "shell-check" "x86_64-unknown-linux-gnu"
        (derivation-with-mounts "runner" "self"
          (list "bin/sh" "-c" "/bin/sh -c 'echo shell-ok'") (list)
          (list (seed-input "runner" "runner") (seed-input "busybox" "busybox")
                (seed-input "loader" "loader") (package-input "tool" "tool-tree" "out"))
          (list (ordinary-output "out"))
          (list (runtime-mount "/bin/sh" "busybox" "self")
                (runtime-mount "/lib/ld-musl-x86_64.so.1" "loader" "self"))))
      (root "shell-check" "out"))"#
        ),
    )
    .unwrap();
    let result = Command::new(cli)
        .args([
            "build",
            module.to_str().unwrap(),
            "--store",
            store.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let root = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        fs::read(
            store
                .join("store")
                .join(root.trim().strip_prefix("/ruix/store/").unwrap())
        )
        .unwrap(),
        b"shell-ok\n"
    );
}

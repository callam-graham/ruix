use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .output()
        .unwrap()
}
fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}
fn ok(output: Output) -> Output {
    assert!(output.status.success(), "{}", text(&output));
    output
}
fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}
#[test]
fn steel_cli_builds_and_checks_the_graph() {
    let temp = tempfile::tempdir().unwrap();
    let seed = temp.path().join("seed");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/seed.rs");
    assert!(
        Command::new("rustc")
            .args([
                "--edition=2024",
                "-C",
                "target-feature=+crt-static",
                "-C",
                "opt-level=2",
                "-C",
                "strip=symbols"
            ])
            .arg(src)
            .arg("-o")
            .arg(&seed)
            .status()
            .unwrap()
            .success()
    );
    let hash = ruix_common::sha256(&fs::read(&seed).unwrap());
    let module = temp.path().join("graph.scm");
    fs::write(&module,format!("(module (origin \"fixture\" \"{hash}\") (text-file \"a\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"hello\") (copy-file \"b\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"a\") (root \"b\" \"out\"))")).unwrap();
    let first = ok(run(&["eval", path(&module)]));
    let second = ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["eval", path(&module)])
        .env("HOME", temp.path().join("different-home"))
        .env("RUIX_TEST_AMBIENT", "different")
        .output()
        .unwrap());
    assert_eq!(first.stdout, second.stdout);
    let parsed: ruix_common::BuildPlan = serde_json::from_slice(&first.stdout).unwrap();
    parsed.validate().unwrap();
    let root = temp.path().join("local-store");
    ok(run(&[
        "import-seed",
        path(&seed),
        &hash,
        "fixture",
        "--store",
        path(&root),
    ]));
    let out = ok(run(&["build", path(&module), "--store", path(&root)]));
    let logical = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert_eq!(
        fs::read(
            root.join("store")
                .join(logical.strip_prefix("/ruix/store/").unwrap())
        )
        .unwrap(),
        b"hello"
    );
    let reused = ok(run(&["build", path(&module), "--store", path(&root)]));
    // The built root is reused without visiting its input.
    assert!(text(&reused).contains("reused 1"));
    ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
        .current_dir(temp.path())
        .args(["import-seed", path(&seed), &hash, "fixture"])
        .output()
        .unwrap());
    let default_build = ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
        .current_dir(temp.path())
        .args(["build", path(&module)])
        .output()
        .unwrap());
    assert_eq!(
        String::from_utf8(default_build.stdout).unwrap().trim(),
        logical
    );
    let scheme = temp.path().join("scheme");
    fs::create_dir_all(scheme.join("packages")).unwrap();
    fs::create_dir_all(scheme.join("services")).unwrap();
    fs::copy(&module, scheme.join("packages/example.scm")).unwrap();
    ok(run(&["check-repo", "--scheme", path(&scheme)]));
    fs::write(
        scheme.join("services/bad.scm"),
        "(module (root \"missing\" \"out\"))",
    )
    .unwrap();
    let result = run(&["check-repo", "--scheme", path(&scheme)]);
    assert!(!result.status.success());
    assert!(text(&result).contains("missing package"));
}
#[test]
fn invalid_graphs_and_host_access_fail_before_store_initialization() {
    let temp = tempfile::tempdir().unwrap();
    let module = temp.path().join("invalid.scm");
    let store = temp.path().join("not-created");
    let prefix =
        "(origin \"fixture\" \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\")";
    let cases = vec![
        (
            "(module (text-file \"a\" \"x86_64-unknown-linux-gnu\" \"missing-origin\" \"x\") (root \"a\" \"out\"))".to_string(),
            "missing origin",
        ),
        (
            format!(
                "(module {prefix} (text-file \"bad/name\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"x\") (root \"bad/name\" \"out\"))"
            ),
            "invalid",
        ),
        (
            format!(
                "(module {prefix} (copy-file \"b\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"missing\") (root \"b\" \"out\"))"
            ),
            "missing package",
        ),
        (
            format!(
                "(module {prefix} (copy-file \"a\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"b\") (copy-file \"b\" \"x86_64-unknown-linux-gnu\" \"fixture\" \"a\") (root \"a\" \"out\"))"
            ),
            "cycle",
        ),
        (
            "(module (origin (list) \"bad\") (root \"x\" \"out\"))".to_string(),
            "expected a string",
        ),
        (
            "(module (current-time))".to_string(),
            "unbound or unsupported identifier current-time",
        ),
        (
            "(module (require \"/etc/passwd\"))".to_string(),
            "unsupported form require",
        ),
    ];
    for (source, expected) in cases {
        fs::write(&module, source).unwrap();
        let out = run(&["build", path(&module), "--store", path(&store)]);
        assert!(!out.status.success());
        assert!(text(&out).contains(expected), "{}", text(&out));
        assert!(!store.exists());
    }
}

#[test]
fn phase_list_recipe_evaluates_to_ir_v4() {
    let temp = tempfile::tempdir().unwrap();
    let module = temp.path().join("phases.scm");
    fs::write(&module, format!(r#"(module (origin "tool" "{}")
      (package "p" "x86_64-unknown-linux-gnu"
        (phase-derivation "tool" "self" (list (seed-input "tool" "tool"))
          (list (ordinary-output "out"))
          (list (build-phase "configure" (list "./configure") (list) (list "tool") (list "out"))
                (build-phase "compile" (list "make") (list (environment "JOBS" "1")) (list "tool") (list "out")))))
      (root "p" "out"))"#, "a".repeat(64))).unwrap();
    let output = ok(run(&["eval", path(&module)]));
    let altered = ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["eval", path(&module)])
        .env("HOME", temp.path().join("other-home"))
        .env("RUIX_TEST_AMBIENT", "different")
        .output()
        .unwrap());
    assert_eq!(output.stdout, altered.stdout);
    let plan: ruix_common::BuildPlan = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan.ir_version, 4);
    assert_eq!(
        plan.derivations[0]
            .phases
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["configure", "compile"]
    );
}

#[test]
fn core_phase3_recipes_validate_deterministically_and_reject_malformed_variants() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/recipes");
    let temp = tempfile::tempdir().unwrap();
    for recipe in ["musl.scm", "busybox.scm", "uutils-echo.scm"] {
        let source = fs::read_to_string(root.join(recipe)).unwrap();
        let module_path = root.join(recipe);
        let first = ok(run(&["eval", path(&module_path)]));
        let second = ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(["eval", module_path.to_str().unwrap()])
            .env("HOME", temp.path().join("different-home"))
            .env("RUIX_TEST_AMBIENT", "different")
            .output()
            .unwrap());
        assert_eq!(first.stdout, second.stdout, "{recipe}");
        let plan: ruix_common::BuildPlan = serde_json::from_slice(&first.stdout).unwrap();
        plan.validate().unwrap();
        assert_eq!(plan.ir_version, 4);

        let malformed = temp.path().join(format!("bad-{recipe}"));
        fs::write(
            &malformed,
            source.replace("(root ", "(current-time) (root "),
        )
        .unwrap();
        let failed = run(&["eval", malformed.to_str().unwrap()]);
        assert!(!failed.status.success(), "{recipe}");
        assert!(
            text(&failed).contains("unbound or unsupported identifier current-time"),
            "{}",
            text(&failed)
        );
    }
    let scheme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scheme");
    let checked = ok(run(&["check-recipes", "--scheme", path(&scheme)]));
    assert!(
        String::from_utf8_lossy(&checked.stdout)
            .contains("checked 102 library file(s) and 55 recipe module(s)")
    );
    assert!(String::from_utf8_lossy(&checked.stdout).contains("checked system "));
}

/// The agent guide shows the worked example inline (agents read the raw
/// Markdown), so it must stay identical to the recipe CI evaluates.
#[test]
fn the_agent_guide_template_is_the_hello_recipe() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let guide = fs::read_to_string(root.join("docs/manual/src/agents.md")).unwrap();
    let hello = fs::read_to_string(root.join("scheme/packages/hello.scm")).unwrap();
    assert!(
        guide.contains(&format!("```scheme\n{hello}```")),
        "docs/manual/src/agents.md's Template A differs from scheme/packages/hello.scm"
    );
}

//! SurrealDB's service type, lowered from scheme/systems/database.scm: its
//! password only as a secret, its memory settings from the container's
//! limit, and its options.

use std::path::{Path, PathBuf};

fn scheme() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scheme")
}

/// The example with its SurrealDB configuration replaced by `options`.
fn evaluate(options: &str) -> Result<ruix_evaluator::OperatingSystem, String> {
    let example = std::fs::read_to_string(scheme().join("systems/database.scm")).unwrap();
    let source = example.replace("(surrealdb-memory-mib 2048)", options);
    assert!(options.contains("2048") || source != example);
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(scheme().join("lib"), dir.path().join("lib")).unwrap();
    std::fs::create_dir(dir.path().join("systems")).unwrap();
    let file = dir.path().join("systems/test.scm");
    std::fs::write(&file, source).unwrap();
    ruix_evaluator::evaluate_operating_system_file(&file).map_err(|e| e.to_string())
}

#[test]
fn surrealdb_runs_in_a_container_with_its_password_as_a_secret() {
    let os = evaluate("(surrealdb-memory-mib 2048)").unwrap();
    let db = &os.manifest.services["surrealdb"];
    assert_eq!(db.user, "surrealdb");
    assert!(db.capabilities.is_empty());
    assert_eq!(
        db.writable.iter().collect::<Vec<_>>(),
        ["/var/lib/surrealdb"]
    );
    assert_eq!(
        db.secrets.iter().collect::<Vec<_>>(),
        ["/run/secrets/surrealdb/root"]
    );
    assert!(db.command[4].ends_with("-surrealdb-4.0.2-out/bin/surreal"));
    assert_eq!(
        db.command[5..],
        [
            "start",
            "--username",
            "root",
            "--bind",
            "127.0.0.1:8000",
            "surrealkv:///var/lib/surrealdb/db"
        ]
    );
    // The password is read by the shell, never an argument or in the manifest.
    assert!(!db.command.iter().any(|a| a == "--password"));
    assert!(!db.environment.contains_key("SURREAL_PASS"));
    // `surreal sql` must not save what is typed (history.txt).
    let command = &os.manifest.static_files["/etc/surrealdb/surreal"];
    assert!(command.contains("sql) cd /proc;;"), "{command}");
    assert!(command.contains("-surrealdb-4.0.2-out/bin/surreal \"$@\""));
    let mib = 1024 * 1024;
    let container = db.container.as_ref().unwrap();
    assert_eq!(container.memory_max, Some(2048 * mib));
    for (name, share) in [
        ("SURREAL_SURREALKV_BLOCK_CACHE_CAPACITY", 512),
        ("SURREAL_SURREALKV_MAX_MEMTABLE_SIZE", 128),
        ("SURREAL_MEMORY_THRESHOLD", 1536),
    ] {
        assert_eq!(db.environment[name], (share * mib).to_string(), "{name}");
    }
}

#[test]
fn surrealdb_options() {
    let os = evaluate(
        "(surrealdb-listen \"127.0.0.1:9000\") (surrealdb-arguments \"--deny-http\" \"mcp\")",
    )
    .unwrap();
    let db = &os.manifest.services["surrealdb"];
    assert_eq!(
        db.command[8..],
        [
            "--bind".to_string(),
            "127.0.0.1:9000".into(),
            "--deny-http".into(),
            "mcp".into(),
            "surrealkv:///var/lib/surrealdb/db".into()
        ][..]
    );
    assert_eq!(
        db.container.as_ref().unwrap().memory_max,
        Some(1024 * 1024 * 1024)
    );
    let error = evaluate("(surrealdb-memory-mib 256)").err().unwrap();
    assert!(error.contains("at least 512"), "{error}");
}

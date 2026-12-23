//! imago's service type, lowered from scheme/systems/photos.scm: what its
//! container can reach, its secrets, and its options.

use std::path::{Path, PathBuf};

const PHOTOS: &str = "(imago-photos \"/srv/photos/imago\")";

fn scheme() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scheme")
}

/// The example with what follows its libraries replaced by `options`.
fn evaluate(options: &str) -> Result<ruix_evaluator::OperatingSystem, String> {
    let example = std::fs::read_to_string(scheme().join("systems/photos.scm")).unwrap();
    let source = example.replace(PHOTOS, options);
    assert!(options == PHOTOS || source != example);
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(scheme().join("lib"), dir.path().join("lib")).unwrap();
    std::fs::create_dir(dir.path().join("systems")).unwrap();
    let file = dir.path().join("systems/test.scm");
    std::fs::write(&file, source).unwrap();
    ruix_evaluator::evaluate_operating_system_file(&file).map_err(|e| e.to_string())
}

fn list(paths: &std::collections::BTreeSet<String>) -> Vec<&str> {
    paths.iter().map(String::as_str).collect()
}

#[test]
fn imago_runs_in_a_container_without_a_network() {
    let os = evaluate(PHOTOS).unwrap();
    let imago = &os.manifest.services["imago"];
    assert_eq!(imago.user, "imago");
    assert!(imago.capabilities.is_empty());
    assert_eq!(
        list(&imago.writable),
        ["/run/imago", "/srv/photos/imago", "/var/lib/imago"]
    );
    assert_eq!(list(&imago.secrets), ["/run/secrets/imago/admin"]);
    let container = imago.container.as_ref().unwrap();
    assert_eq!(container.network, ruix_common::ContainerNetwork::None);
    assert_eq!(list(&container.readable), ["/srv/photos/older"]);
    assert_eq!(container.memory_max, Some(2048 * 1024 * 1024));
    assert!(imago.command[0].ends_with("-imago-0.1.0-out/bin/imago-server"));
    assert_eq!(
        imago.command[1..5],
        [
            "--listen",
            "unix:/run/imago/http.sock",
            "--data",
            "/var/lib/imago"
        ]
    );
    assert_eq!(
        imago.command[7..],
        [
            "--admin-password-file",
            "/run/secrets/imago/admin",
            "--photos",
            "/srv/photos/imago",
            "--library",
            "Ann=/srv/photos/older"
        ]
    );
    let import = &os.manifest.static_files["/etc/imago/imago-import"];
    assert!(import.contains("-imago-0.1.0-out/bin/imago-import \"$@\""));
}

#[test]
fn imago_options() {
    let os = evaluate(
        "(imago-database \"ws://127.0.0.1:8000\") (imago-memory-mib 512) (imago-arguments \"--workers\" \"1\")",
    )
    .unwrap();
    let imago = &os.manifest.services["imago"];
    assert_eq!(list(&imago.writable), ["/run/imago", "/var/lib/imago"]);
    assert_eq!(
        list(&imago.secrets),
        ["/run/secrets/imago/admin", "/run/secrets/imago/db"]
    );
    let container = imago.container.as_ref().unwrap();
    assert_eq!(container.network, ruix_common::ContainerNetwork::Host);
    assert_eq!(container.memory_max, Some(512 * 1024 * 1024));
    assert_eq!(
        imago.command[9..],
        [
            "--db",
            "ws://127.0.0.1:8000",
            "--db-password-file",
            "/run/secrets/imago/db",
            "--library",
            "Ann=/srv/photos/older",
            "--workers",
            "1"
        ]
    );
}

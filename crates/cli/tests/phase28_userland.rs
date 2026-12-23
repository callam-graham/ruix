//! Phase 28: the example systems have no BusyBox but the initramfs's.
use std::path::Path;
use std::process::Command;

#[test]
fn example_systems_name_busybox_only_for_the_initramfs() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let store = tempfile::tempdir().unwrap();
    let mut systems: Vec<_> = std::fs::read_dir(repo.join("scheme/systems"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "scm"))
        .collect();
    systems.sort();
    assert!(systems.len() >= 7, "{systems:?}");
    for system in systems {
        let output = Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(["system", "build", "--dry-run"])
            .arg(&system)
            .arg("--store")
            .arg(store.path().join("store"))
            .current_dir(&repo)
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{}: {}",
            system.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        // Every output the system names: its services', its profile and the
        // boot files'.
        let busybox: Vec<_> = text.lines().filter(|l| l.contains("busybox")).collect();
        assert_eq!(busybox.len(), 1, "{}: {busybox:?}", system.display());
        assert!(
            busybox[0].ends_with("-busybox-1.38.0-out") && text.contains("-profile-out"),
            "{}: {text}",
            system.display()
        );
    }
}

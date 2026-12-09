//! Phase 11: the shared store through `ruix daemon`. Without root, the
//! daemon and its clients run as the test's user; the QEMU gate
//! (`bootstrap/test-qemu-daemon.sh`) checks the separation between real
//! users.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use support::module;

struct Daemon {
    child: Child,
    dir: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn daemon(dir: &Path) -> Daemon {
    let child = Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["daemon", "--store"])
        .arg(dir.join("system"))
        .arg("--socket")
        .arg(dir.join("daemon.sock"))
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .spawn()
        .unwrap();
    for _ in 0..500 {
        if dir.join("daemon.sock").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Daemon {
        child,
        dir: dir.to_owned(),
    }
}

/// A client with its own home (state and configuration).
fn client(d: &Daemon, home: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .current_dir(&d.dir)
        .env("RUIX_DAEMON_SOCKET", d.dir.join("daemon.sock"))
        .env("RUIX_STATE_DIR", d.dir.join(home).join("state"))
        .env("RUIX_CONFIG_DIR", d.dir.join(home).join("config"))
        .output()
        .unwrap()
}

fn ok(out: Output) -> (String, String) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn clients_share_the_daemons_store() {
    let temp = tempfile::tempdir().unwrap();
    let d = daemon(temp.path());
    let greeter = module(temp.path(), "greeter", "probe", "shared\n");
    let g = greeter.to_str().unwrap();

    let (out, err) = ok(client(&d, "alice", &["install", g]));
    assert!(out.contains("profile default generation 1"), "{out}");
    assert!(err.contains("built 1"), "{err}");
    // Another profile (as another user would) gets the same output from
    // the shared store. The users here share a uid, so their per-user
    // directory is the same; the QEMU gate uses real users.
    let (out, err) = ok(client(&d, "bob", &["install", g, "--profile", "bob"]));
    assert!(err.contains("built 0") && err.contains("reused 1"), "{err}");
    let path = out
        .lines()
        .find(|l| l.trim_start().starts_with("greeter\t"))
        .and_then(|l| l.split('\t').nth(2))
        .unwrap()
        .to_owned();
    let system = temp.path().join("system");
    let objects: Vec<_> = fs::read_dir(system.join("store"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with("-greeter-out"))
        .collect();
    assert_eq!(objects.len(), 1, "stored once");

    // Profiles live in the daemon's per-user directory, rooted there.
    let user = std::env::var("USER").unwrap_or_default();
    let per_user = system.join("var/profiles/per-user");
    let dirs: Vec<_> = fs::read_dir(&per_user)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?} (user {user})");
    let manifest = fs::read_to_string(per_user.join(&dirs[0]).join("default/1.json")).unwrap();
    assert!(manifest.contains(&path), "{manifest}");
    let roots = ok(client(
        &d,
        "alice",
        &["root", "list", "--store", system.to_str().unwrap()],
    ))
    .0;
    let uid = unsafe_uid();
    for profile in ["default", "bob"] {
        assert!(
            roots.contains(&format!("user-{uid}-profile-{profile}-1-0")),
            "{roots}"
        );
    }
    let (gc, _) = ok(client(
        &d,
        "alice",
        &["gc", "--dry-run", "--store", system.to_str().unwrap()],
    ));
    assert!(!gc.contains(&path), "{gc}");

    // Clients cannot choose substitutes for the daemon.
    let refused = client(
        &d,
        "alice",
        &[
            "install",
            g,
            "--substitute-urls",
            "file:///tmp",
            "--trusted-keys",
            "/dev/null",
        ],
    );
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("root's substitutes"));
    // A container shell runs the shared profile.
    let (greeting, _) = ok(client(
        &d,
        "alice",
        &[
            "shell",
            "--profile",
            "default",
            "--container",
            "--",
            "probe",
            "greet",
        ],
    ));
    assert_eq!(greeting, "shared\n");
    assert!(
        ok(client(&d, "alice", &["list-generations"]))
            .0
            .contains("generation 1 (current)")
    );
}

fn unsafe_uid() -> u32 {
    // The test's own user, as the daemon sees it.
    fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap()
}

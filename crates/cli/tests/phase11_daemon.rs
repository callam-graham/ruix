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

/// Send `request` on an open connection and read the response.
fn send(
    stream: &mut std::os::unix::net::UnixStream,
    reader: &mut std::io::BufReader<std::os::unix::net::UnixStream>,
    request: serde_json::Value,
) -> serde_json::Value {
    use std::io::{BufRead, Write};
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    stream.write_all(&line).unwrap();
    let mut response = String::new();
    reader.read_line(&mut response).unwrap();
    serde_json::from_str(&response).unwrap()
}

fn connect(
    d: &Daemon,
) -> (
    std::os::unix::net::UnixStream,
    std::io::BufReader<std::os::unix::net::UnixStream>,
) {
    let stream = std::os::unix::net::UnixStream::connect(d.dir.join("daemon.sock")).unwrap();
    let reader = std::io::BufReader::new(stream.try_clone().unwrap());
    (stream, reader)
}

#[test]
fn gc_keeps_what_an_open_connection_built() {
    let temp = tempfile::tempdir().unwrap();
    let d = daemon(temp.path());
    let greeter = module(temp.path(), "greeter", "probe", "kept\n");
    let plan: serde_json::Value =
        serde_json::from_str(&ok(client(&d, "alice", &["eval", greeter.to_str().unwrap()])).0)
            .unwrap();

    // A client builds without adding a root, and keeps its connection.
    let (mut a, mut a_reader) = connect(&d);
    let built = send(
        &mut a,
        &mut a_reader,
        serde_json::json!({"op": "build", "plan": plan}),
    );
    assert_eq!(built["built"], 1, "{built}");

    // `processes` shows the connection and its temporary root.
    let (mut b, mut b_reader) = connect(&d);
    let listed = send(
        &mut b,
        &mut b_reader,
        serde_json::json!({"op": "processes"}),
    );
    let sessions = listed["sessions"].as_array().unwrap();
    assert!(sessions.iter().any(|s| s["temp_roots"] == 1), "{listed}");

    // The store's owner collects through the daemon: the fresh build is
    // kept while the connection that built it is open...
    let gc = |b: &mut std::os::unix::net::UnixStream,
              r: &mut std::io::BufReader<std::os::unix::net::UnixStream>| {
        send(
            b,
            r,
            serde_json::json!({"op": "gc", "allow_no_roots": true}),
        )["collected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let kept = gc(&mut b, &mut b_reader);
    assert!(
        !kept.iter().any(|p| p.ends_with("-greeter-out")),
        "{kept:?}"
    );
    // ...and collected once it closes.
    drop(a_reader);
    drop(a);
    let mut collected = Vec::new();
    for _ in 0..50 {
        collected = gc(&mut b, &mut b_reader);
        if !collected.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        collected.iter().any(|p| p.ends_with("-greeter-out")),
        "{collected:?}"
    );
}

#[test]
fn the_daemon_kills_a_silent_build_at_the_clients_limit() {
    use ruix_common::{BuildPlan, BuilderRef, Derivation, Input, Output, OutputRef, SourceSpec};
    let temp = tempfile::tempdir().unwrap();
    let d = daemon(temp.path());
    // A static program that says nothing for a minute.
    let src = temp.path().join("silent.rs");
    fs::write(
        &src,
        "fn main() { std::thread::sleep(std::time::Duration::from_secs(60)); }",
    )
    .unwrap();
    let bin = temp.path().join("silent");
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-C", "target-feature=+crt-static"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success()
    );
    let body = fs::read(&bin).unwrap();
    let sha256 = ruix_common::sha256(&body);
    let url = support::serve(body);
    let derivation = Derivation {
        network: false,
        name: "silent".into(),
        system: "x86_64-unknown-linux-gnu".into(),
        builder: BuilderRef {
            input: "tool".into(),
            path: "self".into(),
        },
        args: vec![],
        env: Default::default(),
        inputs: [(
            "tool".to_string(),
            Input::Seed {
                sha256: sha256.clone(),
                name: "silent".into(),
            },
        )]
        .into(),
        outputs: [("out".to_string(), Output::Ordinary)].into(),
        mounts: Default::default(),
        phases: vec![],
    };
    let plan = BuildPlan {
        ir_version: 5,
        roots: vec![OutputRef {
            id: derivation.id().unwrap(),
            output: "out".into(),
        }],
        derivations: vec![derivation],
        sources: [(
            "silent".to_string(),
            SourceSpec {
                sha256,
                urls: vec![url],
                content: "binary".into(),
                git: None,
            },
        )]
        .into(),
        ..Default::default()
    };
    let (mut a, mut a_reader) = connect(&d);
    let start = std::time::Instant::now();
    let response = send(
        &mut a,
        &mut a_reader,
        serde_json::json!({"op": "build", "plan": plan, "max_silent_time": 2}),
    );
    let error = response["error"].as_str().unwrap_or_default();
    assert!(error.contains("no output for 2s"), "{response}");
    assert!(start.elapsed() < std::time::Duration::from_secs(30));
    assert!(error.contains("log: "), "{error}");
}

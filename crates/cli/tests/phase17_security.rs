//! Phase 17: grafts that reach dependants, vulnerability identities and
//! reproducibility checks.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};

fn ruix(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .env("RUIX_CONFIG_DIR", "/nonexistent/ruix-test-config")
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .output()
        .unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Serve each body at /<name> on loopback; return the base URL.
fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&request);
            let path = line.split_whitespace().nth(1).unwrap_or("/");
            let body = files
                .iter()
                .find(|(name, _)| path == format!("/{name}"))
                .map(|(_, b)| b.clone())
                .unwrap_or_default();
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = stream.write_all(&body);
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn tarball(entries: &[(&str, Option<&str>, &str)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, link, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_mtime(1);
        match link {
            Some(target) => {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                header.set_mode(0o777);
                builder.append_link(&mut header, path, target).unwrap();
            }
            None => {
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder
                    .append_data(&mut header, path, data.as_bytes())
                    .unwrap();
            }
        }
    }
    builder.into_inner().unwrap()
}

const SYS: &str = "x86_64-unknown-linux-gnu";

fn libs(url: &str, h1: &str, h2: &str) -> String {
    format!(
        r#"(define libs (declarations
             (source "lib1.tar" "{h1}" (list "{url}/lib1.tar") "source")
             (source "lib2.tar" "{h2}" (list "{url}/lib2.tar") "source")
             (unpack "libgreet-1.0" "{SYS}" "lib1.tar" "tar")
             (unpack "libgreet-1.1" "{SYS}" "lib2.tar" "tar")))"#
    )
}

fn backing(store: &std::path::Path, p: &str) -> std::path::PathBuf {
    store
        .join("store")
        .join(p.trim_start_matches("/ruix/store/"))
}

/// A library replaced by a fixed one of the same name length reaches the
/// profile through the application, though neither is named: both are
/// grafted (Guix's cumulative grafts).
#[test]
fn a_replacement_reaches_dependants_without_naming_them() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let store = d.join("store");
    let s = store.to_str().unwrap();
    let lib1 = tarball(&[("share/greeting", None, "hello 1.0\n")]);
    let lib2 = tarball(&[("share/greeting", None, "hello 1.1\n")]);
    let (h1, h2) = (ruix_common::sha256(&lib1), ruix_common::sha256(&lib2));
    let url = serve(vec![("lib1.tar", lib1.clone()), ("lib2.tar", lib2.clone())]);
    fs::write(
        d.join("libs.scm"),
        format!(
            "{}\n(module libs (root \"libgreet-1.0\" \"out\") (root \"libgreet-1.1\" \"out\"))",
            libs(&url, &h1, &h2)
        ),
    )
    .unwrap();
    let built = ok(ruix(&[
        "build",
        d.join("libs.scm").to_str().unwrap(),
        "--store",
        s,
    ]));
    let lines: Vec<&str> = built.lines().collect();
    let (lib1_path, lib2_path) = (lines[0].to_owned(), lines[1].to_owned());

    // The application refers to the library; built so the profile can
    // refer to it.
    let app = tarball(&[("share/app/lib-path", None, &format!("{lib1_path}\n"))]);
    let ha = ruix_common::sha256(&app);
    let url = serve(vec![
        ("lib1.tar", lib1.clone()),
        ("lib2.tar", lib2.clone()),
        ("app.tar", app.clone()),
    ]);
    let app_decls = |url: &str| {
        format!(
            r#"(source "app.tar" "{ha}" (list "{url}/app.tar") "source")
               (unpack "app-1.0" "{SYS}" "app.tar" "tar")"#
        )
    };
    fs::write(
        d.join("app.scm"),
        format!(
            "{}\n(module (declarations libs {}) (root \"app-1.0\" \"out\"))",
            libs(&url, &h1, &h2),
            app_decls(&url)
        ),
    )
    .unwrap();
    let app_path = ok(ruix(&[
        "build",
        d.join("app.scm").to_str().unwrap(),
        "--store",
        s,
    ]))
    .trim()
    .to_owned();
    let profile = tarball(&[("etc/app-path", None, &format!("{app_path}\n"))]);
    let hp = ruix_common::sha256(&profile);
    let url = serve(vec![
        ("lib1.tar", lib1),
        ("lib2.tar", lib2),
        ("app.tar", app),
        ("profile.tar", profile),
    ]);
    let module = |replace: bool| {
        format!(
            r#"{}
            (module (declarations libs {}
                       (source "profile.tar" "{hp}" (list "{url}/profile.tar") "source")
                       (unpack "profile" "{SYS}" "profile.tar" "tar")
                       {})
                    (root "libgreet-1.0" "out")
                    (root "profile" "out"))"#,
            libs(&url, &h1, &h2),
            app_decls(&url),
            if replace {
                r#"(replacement "libgreet-1.0" "libgreet-1.1")"#
            } else {
                ""
            }
        )
    };
    fs::write(d.join("plain.scm"), module(false)).unwrap();
    fs::write(d.join("fixed.scm"), module(true)).unwrap();
    let profile_line = |out: String| {
        out.lines()
            .find(|l| l.ends_with("-profile-out"))
            .unwrap()
            .to_owned()
    };
    let plain = profile_line(ok(ruix(&[
        "build",
        d.join("plain.scm").to_str().unwrap(),
        "--store",
        s,
    ])));
    let out = ruix(&["build", d.join("fixed.scm").to_str().unwrap(), "--store", s]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let built = ok(out);
    let fixed = profile_line(built.clone());
    // The replaced root itself is replaced.
    assert!(
        built.contains(&lib2_path) && !built.contains(&lib1_path),
        "{built}"
    );
    assert_ne!(plain, fixed, "{stderr}");
    assert_eq!(plain.len(), fixed.len());
    // Nothing was rebuilt: the profile and the application were grafted.
    assert!(
        stderr.contains(&format!("grafted {plain} -> {fixed}")),
        "{stderr}"
    );
    let grafted_app = fs::read_to_string(backing(&store, &fixed).join("etc/app-path"))
        .unwrap()
        .trim()
        .to_owned();
    assert_ne!(grafted_app, app_path);
    assert_eq!(
        fs::read_to_string(backing(&store, &grafted_app).join("share/app/lib-path")).unwrap(),
        format!("{lib2_path}\n")
    );
    let closure = ok(ruix(&["closure", &fixed, "--store", s]));
    assert!(
        closure.contains(&lib2_path) && !closure.contains(&lib1_path),
        "{closure}"
    );
    // Opting out builds the plain profile.
    let opted_out = ok(ruix(&[
        "build",
        d.join("fixed.scm").to_str().unwrap(),
        "--store",
        s,
        "--no-grafts",
    ]));
    assert_eq!(profile_line(opted_out), plain);

    // Through the shared daemon store: a user's profile gets the same
    // graft (graft derivations are deterministic), made by the daemon.
    let shared = d.join("shared");
    fs::create_dir_all(&shared).unwrap();
    let socket = shared.join("daemon.sock");
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["daemon", "--store"])
        .arg(shared.join("system"))
        .arg("--socket")
        .arg(&socket)
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .spawn()
        .unwrap();
    for _ in 0..500 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The fixture's packages refer to each other only through their
    // contents (no build inputs), so build them in order, as above.
    let install = |module: &str, profile: &str| {
        Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args([
                "install",
                &d.join(module).to_string_lossy(),
                "--profile",
                profile,
            ])
            .env("RUIX_DAEMON_SOCKET", &socket)
            .env("RUIX_STATE_DIR", shared.join("alice/state"))
            .env("RUIX_CONFIG_DIR", shared.join("alice/config"))
            .output()
            .unwrap()
    };
    let steps = [
        install("libs.scm:libgreet-1.0", "libs"),
        install("app.scm", "app"),
        install("fixed.scm", "fixed"),
    ];
    let _ = daemon.kill();
    let _ = daemon.wait();
    let [libs_out, app_out, installed] = steps;
    ok(libs_out);
    ok(app_out);
    let out = ok(installed);
    let path = out
        .lines()
        .find(|l| l.trim_start().starts_with("profile\t"))
        .and_then(|l| l.split('\t').nth(2))
        .unwrap_or_else(|| panic!("{out}"))
        .to_owned();
    assert_eq!(path, fixed, "the daemon's profile is the graft");
    assert!(
        backing(&shared.join("system"), &fixed)
            .join("etc/app-path")
            .exists()
    );
}

/// `ruix build --check` rebuilds a root bit for bit; `ruix challenge`
/// reports a substitute, signed by a trusted key, whose content differs
/// from the local build.
#[test]
fn check_rebuilds_and_challenge_reports_a_tampered_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let seed = d.join("seed");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/seed.rs");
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
    let store = d.join("store");
    let s = store.to_str().unwrap();
    ok(ruix(&[
        "import-seed",
        seed.to_str().unwrap(),
        &hash,
        "fixture",
        "--store",
        s,
    ]));
    let module = d.join("graph.scm");
    fs::write(
        &module,
        format!(
            r#"(module (origin "fixture" "{hash}")
                 (text-file "a" "{SYS}" "fixture" "hello")
                 (copy-file "b" "{SYS}" "fixture" "a")
                 (root "b" "out"))"#
        ),
    )
    .unwrap();
    let m = module.to_str().unwrap();
    let out = ruix(&["build", m, "--store", s, "--check"]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let b = ok(out).trim().to_owned();
    assert!(stderr.contains("b is reproducible"), "{stderr}");

    // Publish b, signed by a key the challenge trusts.
    let public = ok(ruix(&[
        "substitute-key",
        "generate",
        "test-1",
        "--secret-out",
        d.join("key").to_str().unwrap(),
    ]));
    fs::write(d.join("trusted"), &public).unwrap();
    let served = d.join("served");
    ok(ruix(&[
        "publish",
        &b,
        "--secret-key",
        d.join("key").to_str().unwrap(),
        "--to",
        served.to_str().unwrap(),
        "--store",
        s,
    ]));
    // As a service: publishes, and goes on until it is stopped.
    let again = d.join("served-again");
    let mut service = Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["publish", "--all", "--interval", "1", "--secret-key"])
        .arg(d.join("key"))
        .arg("--to")
        .arg(&again)
        .args(["--store", s])
        .spawn()
        .unwrap();
    let count = |dir: &Path| fs::read_dir(dir).map_or(0, Iterator::count);
    for _ in 0..200 {
        if count(&again) >= count(&served) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let running = service.try_wait().unwrap().is_none();
    service.kill().unwrap();
    service.wait().unwrap();
    assert!(running && count(&again) >= count(&served));
    let refused = ruix(&[
        "publish",
        &b,
        "--interval",
        "0",
        "--secret-key",
        "k",
        "--to",
        "t",
    ]);
    assert!(!refused.status.success());

    let url = format!("file://{}", served.display());
    let challenge = |what: &str| {
        ruix(&[
            "challenge",
            what,
            "--store",
            s,
            "--substitute-urls",
            &url,
            "--trusted-keys",
            d.join("trusted").to_str().unwrap(),
        ])
    };
    let same = ok(challenge(&b));
    assert!(same.starts_with(&format!("same {b}")), "{same}");
    assert!(ok(challenge(m)).starts_with(&format!("same {b}")));

    // A builder (or an attacker holding the key) signs different content.
    let info_file = served.join(format!("{}.info", b.trim_start_matches("/ruix/store/")));
    let mut info =
        ruix_substitute::info::Info::parse(&fs::read_to_string(&info_file).unwrap()).unwrap();
    info.content_hash = "f".repeat(64);
    info.signatures.clear();
    let key = ruix_substitute::keys::SecretKey::parse(&fs::read_to_string(d.join("key")).unwrap())
        .unwrap();
    info.sign(&key).unwrap();
    fs::write(&info_file, info.to_text().unwrap()).unwrap();
    let out = challenge(&b);
    assert!(!out.status.success());
    let report = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(report.starts_with(&format!("differs {b}")), "{report}");
    assert!(
        report.contains(&format!("{}: {}", url, "f".repeat(64))),
        "{report}"
    );
}

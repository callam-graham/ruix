//! Phase 12: grafts. A package referring to libgreet-1.0 is grafted onto
//! libgreet-1.1 by rewriting its references, without rebuilding it.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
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

#[test]
fn grafts_rewrite_references_without_rebuilding() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let store = d.join("store");
    let s = store.to_str().unwrap();
    let lib1 = tarball(&[("share/greeting", None, "hello 1.0\n")]);
    let lib2 = tarball(&[("share/greeting", None, "hello 1.1\n")]);
    let (h1, h2) = (ruix_common::sha256(&lib1), ruix_common::sha256(&lib2));
    // The libraries first, to learn libgreet-1.0's store path.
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
    let mut paths = built.lines();
    let (path1, path2) = (
        paths.next().unwrap().to_owned(),
        paths.next().unwrap().to_owned(),
    );
    assert_eq!(path1.len(), path2.len());

    // An application referring to libgreet-1.0, and its graft onto 1.1.
    let app = tarball(&[("share/app/lib-path", None, &format!("{path1}\n"))]);
    let ha = ruix_common::sha256(&app);
    let url = serve(vec![
        ("lib1.tar", lib1),
        ("lib2.tar", lib2),
        ("app.tar", app),
    ]);
    fs::write(
        d.join("app.scm"),
        format!(
            r#"{}
            (module (declarations libs
                       (source "app.tar" "{ha}" (list "{url}/app.tar") "source")
                       (unpack "app-1.0" "{SYS}" "app.tar" "tar")
                       (graft "app-1.0-grafted" "{SYS}" "app-1.0" (list (list "libgreet-1.0" "libgreet-1.1"))))
                    (root "app-1.0" "out")
                    (root "app-1.0-grafted" "out"))"#,
            libs(&url, &h1, &h2)
        ),
    )
    .unwrap();
    let out = ruix(&["build", d.join("app.scm").to_str().unwrap(), "--store", s]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let built = ok(out);
    let mut paths = built.lines();
    let (app, grafted) = (paths.next().unwrap(), paths.next().unwrap());
    // The application itself was not rebuilt by the graft: one unpack and
    // one graft were built, the libraries reused.
    assert!(stderr.contains("built 2"), "{stderr}");
    let backing = |p: &str| {
        store
            .join("store")
            .join(p.trim_start_matches("/ruix/store/"))
    };
    assert_eq!(
        fs::read_to_string(backing(grafted).join("share/app/lib-path")).unwrap(),
        format!("{path2}\n")
    );
    assert_eq!(
        fs::read_to_string(backing(app).join("share/app/lib-path")).unwrap(),
        format!("{path1}\n"),
        "the original is unchanged"
    );
    // The graft's references name the fixed library, not the old one.
    let closure = ok(ruix(&["closure", grafted, "--store", s]));
    assert!(
        closure.contains(&path2) && !closure.contains(&path1),
        "{closure}"
    );

    // Replacements must keep store paths' lengths.
    fs::write(
        d.join("bad.scm"),
        format!(
            r#"{}
            (module (declarations libs
                       (source "app.tar" "{ha}" (list "{url}/app.tar") "source")
                       (unpack "app-1.0" "{SYS}" "app.tar" "tar")
                       (unpack "libgreet-1.10" "{SYS}" "lib2.tar" "tar")
                       (graft "app-1.0-bad" "{SYS}" "app-1.0" (list (list "libgreet-1.0" "libgreet-1.10"))))
                    (root "app-1.0-bad" "out"))"#,
            libs(&url, &h1, &h2)
        ),
    )
    .unwrap();
    let bad = ruix(&["build", d.join("bad.scm").to_str().unwrap(), "--store", s]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("differ in length"));
}

//! IR v5 single-entry builds: `ruix build` fetches declared sources itself,
//! unpacks them with the orchestrator builtin, and records fetched provenance.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    process::{Command, Output},
};

fn ruix(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .env_remove("all_proxy")
        .env_remove("ALL_PROXY")
        .env("NO_PROXY", "127.0.0.1")
        .env("RUIX_FETCH_RETRY_SECONDS", "0,0")
        .env("RUIX_CONFIG_DIR", "/nonexistent/ruix-test-config")
        .output()
        .unwrap()
}
fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn p(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Serve `body` to up to `count` GETs on loopback; returns the URL.
fn serve(body: Vec<u8>, count: usize) -> String {
    serve_responses(vec![(200, body); count])
}

/// Serve one `(status, body)` response per connection, in order.
fn serve_responses(responses: Vec<(u16, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            let header = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    format!("http://127.0.0.1:{port}/widget-1.0.tar")
}

fn tarball() -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let data = b"hello from a pinned source\n";
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(1);
    header.set_cksum();
    builder
        .append_data(&mut header, "widget-1.0/README", &data[..])
        .unwrap();
    builder.into_inner().unwrap()
}

fn module(dir: &Path, url: &str, hash: &str) -> std::path::PathBuf {
    let lib = dir.join("lib/widget.scm");
    fs::create_dir_all(lib.parent().unwrap()).unwrap();
    fs::write(
        &lib,
        format!(
            r#"(define (pinned-tree name hash url)
                 (declarations (source (string-append name ".tar") hash (list "http://127.0.0.1:9/unreachable.tar" url) "source")
                               (unpack (string-append name "-tree") "{}" (string-append name ".tar") "tar")))"#,
            "x86_64-unknown-linux-gnu"
        ),
    )
    .unwrap();
    let entry = dir.join("chains/widget.scm");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(
        &entry,
        format!(
            r#"(import "../lib/widget.scm") (module (pinned-tree "widget" "{hash}" "{url}") (root "widget-tree" "out"))"#
        ),
    )
    .unwrap();
    entry
}

#[test]
fn build_fetches_declared_sources_and_unpacks_them_in_the_orchestrator() {
    let dir = tempfile::tempdir().unwrap();
    let body = tarball();
    let hash = ruix_common::sha256(&body);
    let url = serve(body, 1);
    let entry = module(dir.path(), &url, &hash);
    let store = dir.path().join("store");

    let plan: serde_json::Value = serde_json::from_str(&ok(ruix(&["eval", p(&entry)]))).unwrap();
    assert_eq!(plan["ir_version"], 5);
    assert_eq!(plan["sources"]["widget.tar"]["content"], "source");

    let built = ok(ruix(&["build", p(&entry), "--store", p(&store)]));
    let out = built.lines().last().unwrap();
    let backing = store
        .join("store")
        .join(out.trim_start_matches("/ruix/store/"));
    assert_eq!(
        fs::read_to_string(backing.join("widget-1.0/README")).unwrap(),
        "hello from a pinned source\n"
    );

    // The first (unreachable) mirror failed; the second was recorded.
    let seeds: serde_json::Value = serde_json::from_str(&ok(ruix(&[
        "seeds",
        "--json",
        p(&entry),
        "--store",
        p(&store),
    ])))
    .unwrap();
    let seed = &seeds["seeds"][0];
    assert_eq!(seed["provenance"], "fetched");
    assert_eq!(seed["host_provided"], false);
    assert_eq!(
        seed["origins"],
        serde_json::json!([{"kind": "fetched", "location": url, "content": "source"}])
    );
    assert_eq!(seeds["counts"]["fetched"], 1);

    // Rebuilding needs no network: the seed and output are reused.
    let again = ruix(&["build", p(&entry), "--store", p(&store)]);
    let summary = String::from_utf8_lossy(&again.stderr).into_owned();
    assert_eq!(ok(again), built);
    assert!(summary.contains("reused 1"), "{summary}");
}

#[test]
fn mismatched_source_bytes_are_never_registered() {
    let dir = tempfile::tempdir().unwrap();
    let url = serve(b"not the pinned archive".to_vec(), 1);
    let entry = module(dir.path(), &url, &ruix_common::sha256(b"something else"));
    let store = dir.path().join("store");
    let out = ruix(&["build", p(&entry), "--store", p(&store)]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("no URL yielded the pinned bytes"), "{err}");
    let inventory = ok(ruix(&["seeds", "--inventory", "--store", p(&store)]));
    assert!(inventory.contains("0 registered seed"), "{inventory}");
}

#[test]
fn transient_fetch_failures_are_retried_and_permanent_ones_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let body = tarball();
    let hash = ruix_common::sha256(&body);
    // A 503, then the archive: the second round fetches it.
    let url = serve_responses(vec![(503, Vec::new()), (200, body.clone())]);
    let entry = module(dir.path(), &url, &hash);
    let store = dir.path().join("store");
    let out = ruix(&["build", p(&entry), "--store", p(&store)]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    assert!(err.contains("retrying 2 URL(s)"), "{err}");

    // A 404 is not retried: only the unreachable URL is tried again.
    let dir = tempfile::tempdir().unwrap();
    let url = serve_responses(vec![(404, Vec::new()), (200, body)]);
    let entry = module(dir.path(), &url, &hash);
    let store = dir.path().join("store");
    let out = ruix(&["build", p(&entry), "--store", p(&store)]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success());
    assert!(err.contains("retrying 1 URL(s)"), "{err}");
    assert!(err.contains("404"), "{err}");
}

#[test]
fn build_takes_substitutes_from_the_configuration_file() {
    let dir = tempfile::tempdir().unwrap();
    let body = tarball();
    let hash = ruix_common::sha256(&body);
    let url = serve(body, 4);
    let entry = module(dir.path(), &url, &hash);
    let built_store = dir.path().join("built");
    let built = ok(ruix(&["build", p(&entry), "--store", p(&built_store)]));
    let out = built.lines().last().unwrap().to_owned();

    let key = dir.path().join("key");
    let public = ok(ruix(&[
        "substitute-key",
        "generate",
        "test-1",
        "--secret-out",
        p(&key),
    ]));
    let served = dir.path().join("served");
    ok(ruix(&[
        "publish",
        &out,
        "--secret-key",
        p(&key),
        "--to",
        p(&served),
        "--store",
        p(&built_store),
    ]));
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("substitutes"),
        format!(
            "# test\n[substitutes]\nurl = file://{}\ntrusted-key = {}\n",
            p(&served),
            public.trim()
        ),
    )
    .unwrap();
    let with_config = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(args)
            .env("RUIX_CONFIG_DIR", &config)
            .env("NO_PROXY", "127.0.0.1")
            .env("RUIX_FETCH_RETRY_SECONDS", "0,0")
            .output()
            .unwrap()
    };
    let fresh = dir.path().join("fresh");
    let output = with_config(&["build", p(&entry), "--store", p(&fresh)]);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(ok(output).lines().last().unwrap(), out);
    assert!(stderr.contains("ruix: substitutes from"), "{stderr}");
    assert!(stderr.contains("built 0, substituted 1"), "{stderr}");

    // A broken configuration is an error, unless substitutes are off.
    fs::write(
        config.join("substitutes"),
        "[substitutes]\nurl = file:///x\n",
    )
    .unwrap();
    let broken = with_config(&["build", p(&entry), "--store", p(&fresh)]);
    assert!(!broken.status.success());
    assert!(
        String::from_utf8_lossy(&broken.stderr)
            .contains("needs at least one url and one trusted-key")
    );
    let off = with_config(&["build", p(&entry), "--store", p(&fresh), "--no-substitutes"]);
    assert_eq!(ok(off).lines().last().unwrap(), out);
}

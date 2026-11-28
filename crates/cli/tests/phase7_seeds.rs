//! Phase 7 measurement: `ruix seeds` closure reports and the trust inventory.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SYSTEM: &str = "x86_64-unknown-linux-gnu";
const EXTERNAL_ID: &str = "b4ea5d31cce3c45c9997a566b11d56eda5c299835a050516aa0ebe29152cf2ca";

fn ruix(args: &[&str]) -> Output {
    // The fetch goes to a loopback server; keep any host proxy out of the way.
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(args)
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .env_remove("https_proxy")
        .env_remove("HTTPS_PROXY")
        .env_remove("all_proxy")
        .env_remove("ALL_PROXY")
        .env("NO_PROXY", "127.0.0.1")
        .output()
        .unwrap()
}
fn ok(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
fn p(path: &Path) -> &str {
    path.to_str().unwrap()
}
fn sha(bytes: &[u8]) -> String {
    ruix_common::sha256(bytes)
}

/// Serve `body` to one HTTP GET on loopback and return the URL.
fn serve_once(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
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
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).unwrap();
        stream.write_all(&body).unwrap();
    });
    format!("http://127.0.0.1:{port}/widget-1.0.tar.gz")
}

struct Fixture {
    _temp: tempfile::TempDir,
    module: PathBuf,
    store: PathBuf,
    unpacker: PathBuf,
    tool: PathBuf,
    host: PathBuf,
    url: String,
}

/// A module whose root `widget` reaches: a local-file builder seed, a fetched
/// source archive (through an unpack derivation), a host-system file seed, an
/// unregistered tree seed, and one raw-ID derivation input outside the module.
fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let unpacker = temp.path().join("ruix-unpack-helper");
    let tool = temp.path().join("widget-build-helper");
    let extra = temp.path().join("ruix-unlisted-helper");
    fs::write(&unpacker, b"unpacker fixture bytes").unwrap();
    fs::write(&tool, b"tool fixture bytes").unwrap();
    fs::write(&extra, b"helper not used by the module").unwrap();
    // A real host-system file, hashed at test time so the pin is exact.
    let host = ["/usr/bin/env", "/bin/sh"]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .expect("host has /usr/bin/env or /bin/sh");
    let host_hash = sha(&fs::read(&host).unwrap());
    let source = b"widget source archive bytes".to_vec();
    let source_hash = sha(&source);
    let url = serve_once(source);
    let module = temp.path().join("widget.scm");
    fs::write(
        &module,
        format!(
            "(module
 (origin \"unpacker\" \"{}\")
 (origin \"tool\" \"{}\")
 (origin \"host-env\" \"{host_hash}\")
 (origin \"widget-source\" \"{source_hash}\")
 (origin-tree \"sdk-tree\" \"{}\")
 (unpack-source \"source-tree\" \"{SYSTEM}\" \"unpacker\" \"widget-source\" \"tar.gz\")
 (package \"widget\" \"{SYSTEM}\"
  (derivation \"tool\" \"self\" (list \"build\") (list)
   (list (package-input \"src\" \"source-tree\" \"out\")
         (seed-input \"tool\" \"tool\")
         (seed-input \"env\" \"host-env\")
         (seed-input \"sdk\" \"sdk-tree\")
         (derivation-input \"gcc\" \"{EXTERNAL_ID}\" \"out\"))
   (list (ordinary-output \"out\"))))
 (root \"widget\" \"out\"))",
            sha(b"unpacker fixture bytes"),
            sha(b"tool fixture bytes"),
            "1".repeat(64),
        ),
    )
    .unwrap();
    let store = temp.path().join("store");
    for (file, bytes, name) in [
        (&unpacker, b"unpacker fixture bytes".as_slice(), "unpacker"),
        (&tool, b"tool fixture bytes".as_slice(), "tool"),
        (
            &extra,
            b"helper not used by the module".as_slice(),
            "unlisted-helper",
        ),
    ] {
        ok(ruix(&[
            "import-seed",
            p(file),
            &sha(bytes),
            name,
            "--store",
            p(&store),
        ]));
    }
    ok(ruix(&[
        "import-seed",
        p(&host),
        &host_hash,
        "host-env",
        "--store",
        p(&store),
    ]));
    ok(ruix(&[
        "fetch-source",
        &url,
        &source_hash,
        "widget-source",
        "--store",
        p(&store),
    ]));
    Fixture {
        _temp: temp,
        module,
        store,
        unpacker,
        tool,
        host,
        url,
    }
}

#[test]
fn seeds_command_reports_transitive_closure_with_provenance() {
    let f = fixture();
    let out = stdout(&ok(ruix(&["seeds", p(&f.module), "--store", p(&f.store)])));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0], "seed closure of widget: 2 derivation(s), 5 seed(s)",
        "{out}"
    );
    let row = |name: &str| {
        lines
            .iter()
            .find(|l| l.split('\t').nth(2) == Some(name))
            .unwrap_or_else(|| panic!("no row for {name}: {out}"))
            .split('\t')
            .collect::<Vec<_>>()
    };
    // Host-provided bytes carry the `!` trust-target marker.
    assert_eq!(row("unpacker")[..2], ["!", "local-file"]);
    assert_eq!(row("unpacker")[5], p(&f.unpacker));
    assert_eq!(row("tool")[..2], ["!", "local-file"]);
    assert_eq!(row("tool")[5], p(&f.tool));
    assert_eq!(row("host-env")[..2], ["!", "host-system"]);
    assert_eq!(row("host-env")[5], p(&f.host));
    assert_eq!(row("widget-source")[..2], [" ", "fetched"]);
    assert_eq!(row("widget-source")[5], f.url);
    assert_eq!(row("sdk-tree")[..2], [" ", "unregistered"]);
    assert_eq!(row("sdk-tree")[5], "-");
    assert!(row("widget-source")[3].starts_with("/ruix/store/"));
    assert!(row("widget-source")[3].ends_with("-widget-source"));
    assert_eq!(row("widget-source")[4], sha(b"widget source archive bytes"));
    // Seeds registered in the store but outside the closure are not listed.
    assert!(!out.contains("unlisted-helper"), "{out}");
    assert!(
        out.contains("counts: fetched=1 host-system=1 local-file=2 unrecorded=0 unregistered=1")
    );
    assert!(out.contains(&format!(
        "external input (seeds not visible): {EXTERNAL_ID} out"
    )));
}

#[test]
fn seeds_json_is_stable_and_ordered() {
    let f = fixture();
    let first = ok(ruix(&[
        "seeds",
        "--json",
        p(&f.module),
        "--store",
        p(&f.store),
    ]));
    // Option order and ambient environment do not change the document.
    let second = ok(Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["seeds", p(&f.module), "--store", p(&f.store), "--json"])
        .env("HOME", "/nonexistent-home")
        .env("RUIX_TEST_AMBIENT", "different")
        .output()
        .unwrap());
    assert_eq!(first.stdout, second.stdout);
    let doc: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(doc["format"], "ruix-seeds-v1");
    assert_eq!(doc["derivations"], serde_json::json!(["widget"]));
    assert_eq!(doc["roots"][0]["name"], "widget");
    assert_eq!(doc["roots"][0]["output"], "out");
    assert_eq!(doc["closure_derivations"], 2);
    assert_eq!(
        doc["counts"],
        serde_json::json!({"fetched": 1, "host-system": 1, "local-file": 2, "unrecorded": 0, "unregistered": 1})
    );
    assert_eq!(
        doc["external_inputs"],
        serde_json::json!([{"id": EXTERNAL_ID, "output": "out"}])
    );
    let seeds = doc["seeds"].as_array().unwrap();
    assert_eq!(seeds.len(), 5);
    let paths: Vec<&str> = seeds.iter().map(|s| s["path"].as_str().unwrap()).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted, "seeds must be ordered by store path");
    let by_name = |name: &str| {
        seeds
            .iter()
            .find(|s| s["name"] == name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let source = by_name("widget-source");
    assert_eq!(source["provenance"], "fetched");
    assert_eq!(source["host_provided"], false);
    assert_eq!(source["form"], "file");
    assert_eq!(source["used_by"], serde_json::json!(["source-tree"]));
    assert_eq!(
        source["origins"],
        serde_json::json!([{"kind": "fetched", "location": f.url, "content": "unknown"}])
    );
    let host = by_name("host-env");
    assert_eq!(host["provenance"], "host-system");
    assert_eq!(host["host_provided"], true);
    assert_eq!(host["used_by"], serde_json::json!(["widget"]));
    assert_eq!(by_name("sdk-tree")["form"], "tree");
    assert_eq!(by_name("sdk-tree")["provenance"], "unregistered");
    assert_eq!(by_name("sdk-tree")["origins"], serde_json::json!([]));

    // Without a store nothing is registered, and no store is created.
    let absent = f.store.with_file_name("absent-store");
    let bare = ok(ruix(&[
        "seeds",
        "--json",
        p(&f.module),
        "--store",
        p(&absent),
    ]));
    assert!(!absent.exists());
    let doc: serde_json::Value = serde_json::from_slice(&bare.stdout).unwrap();
    assert_eq!(doc["counts"]["unregistered"], 5);
    assert!(String::from_utf8_lossy(&bare.stderr).contains("no store at"));
}

#[test]
fn inventory_lists_every_registered_seed_including_legacy_imports() {
    let f = fixture();
    let out = ok(ruix(&[
        "seeds",
        "--inventory",
        "--json",
        "--store",
        p(&f.store),
    ]));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["format"], "ruix-seed-inventory-v1");
    let seeds = doc["seeds"].as_array().unwrap();
    let names: Vec<&str> = seeds.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(seeds.len(), 5, "{names:?}");
    // The helper no module references is still inventoried.
    let helper = seeds
        .iter()
        .find(|s| s["name"] == "unlisted-helper")
        .unwrap();
    assert_eq!(helper["provenance"], "local-file");
    assert_eq!(helper["host_provided"], true);
    assert_eq!(
        doc["counts"],
        serde_json::json!({"fetched": 1, "host-system": 1, "local-file": 3, "unrecorded": 0, "unregistered": 0})
    );
    let paths: Vec<&str> = seeds.iter().map(|s| s["path"].as_str().unwrap()).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted);
    let again = ok(ruix(&[
        "seeds",
        "--json",
        "--inventory",
        "--store",
        p(&f.store),
    ]));
    assert_eq!(out.stdout, again.stdout);

    // Simulate a store populated before provenance recording existed.
    let db = rusqlite::Connection::open(f.store.join("metadata.sqlite")).unwrap();
    db.execute(
        "DELETE FROM seed_origins WHERE path IN (SELECT path FROM seeds WHERE name='tool')",
        [],
    )
    .unwrap();
    drop(db);
    let text = stdout(&ok(ruix(&["seeds", "--inventory", "--store", p(&f.store)])));
    assert!(
        text.starts_with("seed inventory: 5 registered seed(s)\n"),
        "{text}"
    );
    let tool = text
        .lines()
        .find(|l| l.split('\t').nth(2) == Some("tool"))
        .unwrap();
    assert!(tool.starts_with(" \tunrecorded\ttool\t"), "{tool}");
    assert!(tool.ends_with("\t-"));
    assert!(
        text.contains("counts: fetched=1 host-system=1 local-file=2 unrecorded=1 unregistered=0")
    );
    // Re-importing backfills the origin for a legacy seed.
    ok(ruix(&[
        "import-seed",
        p(&f.tool),
        &sha(b"tool fixture bytes"),
        "tool",
        "--store",
        p(&f.store),
    ]));
    let text = stdout(&ok(ruix(&["seeds", "--inventory", "--store", p(&f.store)])));
    assert!(text.contains("unrecorded=0"), "{text}");
}

#[test]
fn seeds_rejects_malformed_invocations() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("store");
    for args in [
        vec!["seeds"],
        vec!["seeds", "--inventory", "extra.scm", "--store", p(&store)],
        vec!["seeds", "--json", "--json", "x.scm"],
        vec!["seeds", "--bogus", "x", "x.scm"],
        vec!["seeds", "a.scm", "b.scm"],
    ] {
        let out = ruix(&args);
        assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
    }
    let missing = ruix(&["seeds", p(&temp.path().join("missing.scm"))]);
    assert!(!missing.status.success());
}

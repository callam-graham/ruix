//! Phase 14: a source whose upstream URL is gone is fetched from a source
//! mirror (named by its hash), and the bytes must still match the pin.

mod support;

use std::fs;
use std::process::Command;

fn build(dir: &std::path::Path, module: &std::path::Path, mirrors: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["build"])
        .arg(module)
        .arg("--store")
        .arg(dir.join("store"))
        .args(["--no-substitutes", "--source-mirrors", mirrors])
        .env("RUIX_FETCH_RETRY_SECONDS", "")
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("http_proxy")
        .env_remove("HTTP_PROXY")
        .output()
        .unwrap()
}

#[test]
fn a_gone_source_comes_from_the_mirror() {
    let temp = tempfile::tempdir().unwrap();
    let body = support::tarball("probe", "mirrored\n");
    let hash = ruix_common::sha256(&body);
    // Upstream refuses connections; the mirror serves the bytes.
    let mirror = support::serve(body).replace("/package.tar", "");
    let module = temp.path().join("m.scm");
    fs::write(
        &module,
        format!(
            r#"(module (declarations (source "m.tar" "{hash}" (list "http://127.0.0.1:1/gone.tar") "binary")
                                    (unpack "m" "x86_64-unknown-linux-gnu" "m.tar" "tar"))
                      (root "m" "out"))"#
        ),
    )
    .unwrap();
    let out = build(
        temp.path(),
        &module,
        &format!("{mirror}/sources-{{prefix}}/{{sha256}}"),
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let prefix = &hash[..1];
    assert!(
        err.contains(&format!("from the mirror {mirror}/sources-{prefix}/{hash}")),
        "{err}"
    );

    // A mirror serving other bytes does not satisfy the pin.
    let wrong = support::serve(b"not the source".to_vec()).replace("/package.tar", "");
    let temp2 = tempfile::tempdir().unwrap();
    let out = build(temp2.path(), &module, &format!("{wrong}/{{sha256}}"));
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no URL yielded the pinned bytes"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

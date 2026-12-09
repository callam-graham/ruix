//! Helpers shared by the Phase 10 and 11 tests: a static probe program
//! packaged as served tarballs.
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub fn probe() -> &'static [u8] {
    static PROBE: OnceLock<Vec<u8>> = OnceLock::new();
    PROBE.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("probe");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/probe.rs");
        let status = Command::new("rustc")
            .args([
                "--edition=2024",
                "-C",
                "target-feature=+crt-static",
                "-C",
                "opt-level=1",
            ])
            .arg(src)
            .arg("-o")
            .arg(&out)
            .status()
            .unwrap();
        assert!(status.success());
        fs::read(out).unwrap()
    })
}

/// A package tarball: `bin/<program>` (the probe) and
/// `share/<program>/greeting`.
pub fn tarball(program: &str, greeting: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, data, mode) in [
        (format!("bin/{program}"), probe().to_vec(), 0o755),
        (
            format!("share/{program}/greeting"),
            greeting.as_bytes().to_vec(),
            0o644,
        ),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_mtime(1);
        header.set_cksum();
        builder.append_data(&mut header, path, &data[..]).unwrap();
    }
    builder.into_inner().unwrap()
}

/// Serve `body` on loopback for every GET; return the URL.
pub fn serve(body: Vec<u8>) -> String {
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
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    format!("http://127.0.0.1:{port}/package.tar")
}

/// Write a module whose root `<name>` is the package tarball.
pub fn module(dir: &Path, name: &str, program: &str, greeting: &str) -> PathBuf {
    let body = tarball(program, greeting);
    let hash = ruix_common::sha256(&body);
    let url = serve(body);
    let path = dir.join(format!("{name}.scm"));
    fs::write(
        &path,
        format!(
            r#"(module (declarations (source "{name}.tar" "{hash}" (list "{url}") "binary")
                                    (unpack "{name}" "x86_64-unknown-linux-gnu" "{name}.tar" "tar"))
                      (root "{name}" "out"))"#
        ),
    )
    .unwrap();
    path
}

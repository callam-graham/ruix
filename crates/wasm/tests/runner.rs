//! ruix-wasm end to end: the test components (tests/components) built for
//! wasm32-wasip2, run and served by the ruix-wasm binary, each grant
//! checked from inside the component. Skipped when the wasm32-wasip2
//! target is not installed (`rustup target add wasm32-wasip2`).

use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// Build a test component; `None` when this toolchain cannot.
fn component(name: &str, file: &str) -> Option<PathBuf> {
    let libdir = Command::new("rustc")
        .args(["--print", "target-libdir", "--target", "wasm32-wasip2"])
        .output()
        .ok()?;
    let libdir = String::from_utf8_lossy(&libdir.stdout).trim().to_owned();
    if libdir.is_empty() || !Path::new(&libdir).exists() {
        eprintln!("skipped: the wasm32-wasip2 target is not installed");
        return None;
    }
    let target = PathBuf::from(ROOT).join("../../target/wasm-components");
    let status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-wasip2",
            "--manifest-path",
        ])
        .arg(
            PathBuf::from(ROOT)
                .join("tests/components")
                .join(name)
                .join("Cargo.toml"),
        )
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("cargo");
    assert!(status.success(), "building {name} failed");
    Some(target.join("wasm32-wasip2/release").join(file))
}

const RUNNER: &str = env!("CARGO_BIN_EXE_ruix-wasm");

#[test]
fn a_command_component_sees_only_its_grants() {
    let Some(cli) = component("hello-cli", "hello-cli.wasm") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note"), "granted\n").unwrap();
    let run = |extra: &[&str], args: &[&str]| {
        let output = Command::new(RUNNER)
            .arg("run")
            .arg(&cli)
            .args(extra)
            .arg("--")
            .args(args)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    let data = format!("{}::/data", dir.path().display());
    let (code, out) = run(
        &["--dir-ro", &data, "--env", "GREETING=hi"],
        &["/data/note", "x"],
    );
    // exit(3) is 3 where the component's Rust uses WASI's exit-with-code
    // (recent toolchains), else only "failure" reaches the host: 1.
    assert!(matches!(code, Some(3) | Some(1)), "{code:?} {out}");
    assert!(out.contains("args=/data/note,x\n"), "{out}");
    assert!(out.contains("GREETING=hi\n"), "{out}");
    assert!(out.contains("read: granted\n"), "{out}");
    // Nothing of the machine's file system is visible without a grant.
    let (_, out) = run(&[], &["/etc/passwd"]);
    assert!(out.contains("error:"), "{out}");
    let (_, out) = run(&["--dir-ro", &data], &["/etc/passwd"]);
    assert!(out.contains("error:"), "{out}");
}

struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A TCP listener answering "pong" to whatever it reads; its address.
fn echo() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 4];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"pong");
        }
    });
    addr
}

/// A plain HTTP server answering 204 to everything; its address.
fn http_server() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n");
        }
    });
    addr
}

async fn get(socket: &Path, path: &str) -> (u16, String) {
    let stream = tokio::net::UnixStream::connect(socket).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri(path)
        .header("host", "app.test")
        .body(Empty::<bytes::Bytes>::new())
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    let status = response.status().as_u16();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[test]
fn an_http_component_is_served_with_only_its_grants() {
    let Some(http) = component("hello-http", "hello_http.wasm") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (data, state) = (dir.path().join("data"), dir.path().join("state"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(data.join("note"), "granted\n").unwrap();
    let socket = dir.path().join("http.sock");
    let (allowed, refused, web) = (echo(), echo(), http_server());
    let _server = Child(
        Command::new(RUNNER)
            .arg("serve")
            .arg(&http)
            .arg("--unix")
            .arg(&socket)
            .args(["--dir-ro", &format!("{}::/data", data.display())])
            .args(["--dir", &format!("{}::/state", state.display())])
            .args(["--env", "GREETING=hi"])
            .args(["--allow-connect", &allowed.to_string()])
            .args(["--allow-http", &web.to_string()])
            .args(["--memory-mib", "64", "--timeout-seconds", "2"])
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let until = Instant::now() + Duration::from_secs(60);
    while !socket.exists() {
        assert!(Instant::now() < until, "ruix-wasm did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let ok = |(status, body): (u16, String)| {
            assert_eq!(status, 200, "{body}");
            body
        };
        assert_eq!(ok(get(&socket, "/").await), "hello from wasm; GREETING=hi");
        assert_eq!(ok(get(&socket, "/read?/data/note").await), "read: granted");
        assert!(ok(get(&socket, "/read?/etc/passwd").await).starts_with("error:"));
        // Read-only and writable grants.
        assert!(ok(get(&socket, "/write?/data/new").await).starts_with("error:"));
        assert!(!data.join("new").exists());
        assert_eq!(ok(get(&socket, "/write?/state/new").await), "wrote");
        assert_eq!(
            std::fs::read_to_string(state.join("new")).unwrap(),
            "written"
        );
        // Sockets: only the granted address.
        assert_eq!(
            ok(get(&socket, &format!("/connect?{allowed}")).await),
            "connected: pong"
        );
        assert!(ok(get(&socket, &format!("/connect?{refused}")).await).starts_with("error:"));
        // Outgoing HTTP: only the granted host.
        assert_eq!(
            ok(get(&socket, &format!("/fetch?http://{web}/")).await),
            "status 204"
        );
        let other = http_server();
        let refused = ok(get(&socket, &format!("/fetch?http://{other}/")).await);
        assert!(refused.contains("HttpRequestDenied"), "{refused}");
        // Memory and time limits end the request, not the server.
        assert_eq!(get(&socket, "/grow").await.0, 500);
        let started = Instant::now();
        assert_eq!(get(&socket, "/spin").await.0, 500);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(ok(get(&socket, "/").await), "hello from wasm; GREETING=hi");
    });
}

//! Phase 10: user profiles, `ruix shell` and `ruix pack`, without root.
//! Packages are trees unpacked from served tarballs holding a static test
//! program (`tests/fixtures/probe.rs`); `ruix shell` runs it through
//! Bubblewrap.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn probe() -> &'static [u8] {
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
fn tarball(program: &str, greeting: &str) -> Vec<u8> {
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
fn serve(body: Vec<u8>) -> String {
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
fn module(dir: &Path, name: &str, program: &str, greeting: &str) -> PathBuf {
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

struct User {
    dir: PathBuf,
}

impl User {
    fn ruix(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(args)
            .current_dir(&self.dir)
            .env("RUIX_STATE_DIR", self.dir.join("state"))
            .env("RUIX_CONFIG_DIR", self.dir.join("config"))
            .env("NO_PROXY", "127.0.0.1")
            .env_remove("http_proxy")
            .env_remove("HTTP_PROXY")
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let out = self.ruix(args);
        assert!(
            out.status.success(),
            "ruix {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
    fn fails(&self, args: &[&str], reason: &str) {
        let out = self.ruix(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "ruix {args:?} succeeded");
        assert!(stderr.contains(reason), "ruix {args:?}: {stderr}");
    }
    fn greet(&self, container: bool) -> String {
        let mut args = vec!["shell", "--profile", "default"];
        if container {
            args.push("--container");
        }
        args.extend(["--", "probe", "greet"]);
        self.ok(&args)
    }
}

fn user() -> (tempfile::TempDir, User) {
    let temp = tempfile::tempdir().unwrap();
    let user = User {
        dir: temp.path().to_owned(),
    };
    (temp, user)
}

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn install_upgrade_remove_and_roll_back_without_root() {
    let (_temp, u) = user();
    let greeter = module(&u.dir, "greeter", "probe", "hello v1\n");
    let out = u.ok(&["install", path(&greeter)]);
    assert!(out.contains("profile default generation 1"), "{out}");
    assert_eq!(u.greet(false), "hello v1\n");
    assert_eq!(u.greet(true), "hello v1\n");
    let v1 = fs::read_link(u.dir.join("state/profiles/default/1/bin/probe")).unwrap();
    assert!(v1.starts_with("/ruix/store/"));

    // A new version of the recipe: upgrade re-evaluates the module.
    module(&u.dir, "greeter", "probe", "hello v2\n");
    assert!(u.ok(&["upgrade"]).contains("generation 2"));
    assert_eq!(u.greet(true), "hello v2\n");
    assert!(u.ok(&["upgrade"]).contains("nothing to upgrade"));

    assert!(
        u.ok(&["roll-back"])
            .contains("switched from generation 2 to 1")
    );
    assert_eq!(u.greet(true), "hello v1\n");
    u.fails(&["roll-back"], "oldest generation");
    u.ok(&["switch-generation", "2"]);
    assert_eq!(u.greet(false), "hello v2\n");

    // A second package, then its removal; a clashing one is refused.
    let other = module(&u.dir, "other", "other", "other\n");
    u.ok(&["install", path(&other)]);
    assert_eq!(
        u.ok(&["shell", "--profile", "default", "--", "other", "greet"]),
        "other\n"
    );
    let clash = module(&u.dir, "clash", "probe", "clash\n");
    u.fails(&["install", path(&clash)], "profile collision at");
    u.ok(&["remove", "other"]);
    u.fails(&["remove", "other"], "has no package other");
    let listed = u.ok(&["list-generations"]);
    assert!(listed.contains("generation 4 (current)"), "{listed}");
    assert_eq!(listed.matches("  greeter\t").count(), 4, "{listed}");

    // The profile's generations keep their packages through gc.
    let store = u.dir.join("state/store");
    u.ok(&["gc", "--store", path(&store)]);
    let backing = store
        .join("store")
        .join(v1.components().nth(3).unwrap().as_os_str());
    assert!(backing.exists(), "{}", backing.display());
    u.ok(&["roll-back"]);
    u.ok(&["roll-back"]);
    assert_eq!(u.greet(true), "hello v2\n");
}

#[test]
fn a_container_shell_sees_only_the_requested_packages() {
    let (_temp, u) = user();
    let greeter = module(&u.dir, "greeter", "probe", "hello\n");
    let g = path(&greeter);
    let listed = u.ok(&[
        "shell",
        g,
        "--container",
        "--",
        "probe",
        "ls",
        "/ruix/store",
    ]);
    let store = u.dir.join("state/store");
    let closure = u.ok(&["closure", "--store", path(&store), &{
        let link = u.ok(&["build", g, "--store", path(&store)]);
        link.trim().to_owned()
    }]);
    let expected: Vec<_> = closure
        .lines()
        .map(|l| l.trim_start_matches("/ruix/store/").to_owned())
        .collect();
    assert_eq!(listed.lines().collect::<Vec<_>>(), expected);
    assert_eq!(expected.len(), 1);
    // Nothing of the host but the current directory.
    for host in ["/usr", "/etc/passwd", "/home"] {
        let out = u.ruix(&["shell", g, "--container", "--", "probe", "exists", host]);
        assert_eq!(out.status.code(), Some(1), "{host} is visible");
    }
    let root = u.ok(&["shell", g, "--container", "--", "probe", "ls", "/"]);
    let top = u.dir.components().nth(1).unwrap();
    let mut wanted = vec!["bin", "dev", "proc", "ruix", "tmp"];
    let top = top.as_os_str().to_str().unwrap();
    if !wanted.contains(&top) {
        wanted.push(top);
        wanted.sort();
    }
    assert_eq!(root.lines().collect::<Vec<_>>(), wanted);
    u.ok(&[
        "shell",
        g,
        "--container",
        "--",
        "probe",
        "exists",
        path(&greeter),
    ]);
    // Without --container the host stays visible.
    u.ok(&["shell", g, "--", "probe", "exists", "/usr"]);
    u.fails(
        &["shell", g, "--network", "--", "probe", "ls", "/"],
        "--network applies to --container",
    );
}

fn entries(tarball: &[u8]) -> Vec<(String, Option<String>, Vec<u8>)> {
    let mut archive = tar::Archive::new(tarball);
    archive
        .entries()
        .unwrap()
        .map(|e| {
            let mut e = e.unwrap();
            let name = e.path().unwrap().to_string_lossy().into_owned();
            let link = e
                .link_name()
                .unwrap()
                .map(|l| l.to_string_lossy().into_owned());
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            (name, link, data)
        })
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    ruix_common::sha256(data)
}

#[test]
fn packs_are_reproducible_tarballs_and_oci_images() {
    let (_temp, u) = user();
    let greeter = module(&u.dir, "greeter", "probe", "hello\n");
    let g = path(&greeter);
    let a = u.dir.join("a.tar");
    let b = u.dir.join("b.tar");
    u.ok(&["pack", g, "--output", path(&a)]);
    u.ok(&["pack", g, "--output", path(&b), "--symlink", "/bin=bin"]);
    let bytes = fs::read(&a).unwrap();
    assert_eq!(bytes, fs::read(&b).unwrap());
    let listed = entries(&bytes);
    let find = |name: &str| listed.iter().find(|e| e.0 == name);
    assert_eq!(find("bin").unwrap().1.as_deref(), Some("/ruix/profile/bin"));
    let link = find("ruix/profile/bin/probe").unwrap().1.clone().unwrap();
    let program = find(link.trim_start_matches('/')).unwrap();
    assert_eq!(program.2, probe());

    let image = u.dir.join("image.tar");
    u.ok(&[
        "pack",
        g,
        "--format",
        "oci",
        "--output",
        path(&image),
        "--entry-point",
        "bin/probe",
        "--tag",
        "greeter:1",
    ]);
    let listed = entries(&fs::read(&image).unwrap());
    let blob = |digest: &str| {
        let digest = digest.trim_start_matches("sha256:");
        let entry = listed
            .iter()
            .find(|e| e.0 == format!("blobs/sha256/{digest}"))
            .unwrap();
        assert_eq!(sha256_hex(&entry.2), digest);
        entry.2.clone()
    };
    let json = |data: &[u8]| serde_json::from_slice::<serde_json::Value>(data).unwrap();
    let index = json(&listed.iter().find(|e| e.0 == "index.json").unwrap().2);
    let manifest = json(&blob(index["manifests"][0]["digest"].as_str().unwrap()));
    let config = json(&blob(manifest["config"]["digest"].as_str().unwrap()));
    let layer = blob(manifest["layers"][0]["digest"].as_str().unwrap());
    assert_eq!(layer, bytes, "the layer is the tarball");
    assert_eq!(config["config"]["Entrypoint"][0], "/ruix/profile/bin/probe");
    assert_eq!(
        config["rootfs"]["diff_ids"][0],
        manifest["layers"][0]["digest"]
    );
    let docker = json(&listed.iter().find(|e| e.0 == "manifest.json").unwrap().2);
    assert_eq!(docker[0]["RepoTags"][0], "greeter:1");
}

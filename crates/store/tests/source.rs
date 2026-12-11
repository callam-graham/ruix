use ruix_common::{Input, sha256};
use ruix_store::{ArchiveFormat, Store, unpack_archive};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread,
};
fn serve(body: &'static [u8], status: &'static str) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(body).unwrap();
    });
    (format!("http://{address}/source"), handle)
}
#[test]
fn fetch_requires_verified_bytes_and_reuses_registered_content() {
    let root = tempfile::tempdir().unwrap();
    let mut store = Store::open(root.path().join("store")).unwrap();
    let (url, server) = serve(b"downloaded source", "200 OK");
    let digest = sha256(b"downloaded source");
    let logical = store.fetch_source(&url, &digest, "source").unwrap();
    server.join().unwrap();
    assert_eq!(
        fs::read(store.backing_path(&logical).unwrap()).unwrap(),
        b"downloaded source"
    );
    assert_eq!(
        store.fetch_source(&url, &digest, "source").unwrap(),
        logical
    );
    let (url, server) = serve(b"incorrect", "200 OK");
    let expected = sha256(b"expected");
    assert!(store.fetch_source(&url, &expected, "bad").is_err());
    server.join().unwrap();
    assert!(
        store
            .verify_seed(&Input::Seed {
                sha256: expected,
                name: "bad".into()
            })
            .is_err()
    );
    let (url, server) = serve(b"missing", "404 Not Found");
    assert!(
        store
            .fetch_source(&url, &sha256(b"missing"), "missing")
            .is_err()
    );
    server.join().unwrap();
    assert!(
        store
            .fetch_source("file:///etc/passwd", &digest, "bad")
            .is_err()
    );
}
#[test]
fn fetch_over_host_imported_bytes_records_a_url_only_after_a_verified_download() {
    let root = tempfile::tempdir().unwrap();
    let mut store = Store::open(root.path().join("store")).unwrap();
    let host = root.path().join("host-copy");
    fs::write(&host, b"pinned bytes").unwrap();
    let digest = sha256(b"pinned bytes");
    let logical = store.import_seed(&host, &digest, "pinned").unwrap();
    // The URL serves different bytes: no fetched origin may be recorded.
    let (url, server) = serve(b"something else", "200 OK");
    assert!(store.fetch_source(&url, &digest, "pinned").is_err());
    server.join().unwrap();
    let record = store.seed_record(&logical).unwrap().unwrap();
    assert_eq!(record.provenance(), ruix_store::Provenance::LocalFile);
    assert!(
        record
            .origins
            .iter()
            .all(|o| o.kind != ruix_store::OriginKind::Fetched)
    );
    // The URL serves the pinned bytes: now the download is recorded.
    let (url, server) = serve(b"pinned bytes", "200 OK");
    assert_eq!(
        store
            .fetch_source_with(&url, &digest, "pinned", ruix_store::SeedContent::Source)
            .unwrap(),
        logical
    );
    server.join().unwrap();
    let record = store.seed_record(&logical).unwrap().unwrap();
    assert_eq!(record.provenance(), ruix_store::Provenance::Fetched);
    assert!(record.is_fetched_source());
    // A repeat fetch of the same verified URL needs no network.
    assert_eq!(
        store.fetch_source(&url, &digest, "pinned").unwrap(),
        logical
    );
}
fn archive(path: &Path, link: bool, traversal: bool) {
    let file = fs::File::create(path).unwrap();
    let mut tar = tar::Builder::new(file);
    let mut h = tar::Header::new_gnu();
    h.set_mode(0o755);
    h.set_size(4);
    h.set_entry_type(tar::EntryType::Regular);
    if traversal {
        h.as_mut_bytes()[..100].fill(0);
        h.as_mut_bytes()[..11].copy_from_slice(b"../escape!!");
        h.set_cksum();
        tar.append(&h, &b"data"[..]).unwrap();
    } else {
        h.set_cksum();
        tar.append_data(&mut h, "pkg/bin", &b"data"[..]).unwrap();
    }
    if link {
        let mut h = tar::Header::new_gnu();
        h.set_size(0);
        h.set_mode(0o777);
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_link_name("../../outside").unwrap();
        h.set_cksum();
        tar.append_data(&mut h, "pkg/link", std::io::empty())
            .unwrap();
    }
    tar.finish().unwrap();
}
#[test]
fn archive_extraction_is_atomic_and_rejects_escaping_entries() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let temp = tempfile::tempdir().unwrap();
    let tar = temp.path().join("source.tar");
    let dst = temp.path().join("result");
    archive(&tar, false, false);
    unpack_archive(&tar, &dst, ArchiveFormat::Tar).unwrap();
    assert_eq!(fs::read(dst.join("pkg/bin")).unwrap(), b"data");
    assert_eq!(
        fs::metadata(dst.join("pkg/bin"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(fs::metadata(dst.join("pkg/bin")).unwrap().mtime(), 1);
    assert!(unpack_archive(&tar, &dst, ArchiveFormat::Tar).is_err());
    let raw = fs::read(&tar).unwrap();
    for (name, format) in [("gzip", ArchiveFormat::TarGz), ("xz", ArchiveFormat::TarXz)] {
        let compressed = temp.path().join(format!("{name}.tar"));
        let output = fs::File::create(&compressed).unwrap();
        match format {
            ArchiveFormat::TarGz => {
                let mut enc = flate2::write::GzEncoder::new(output, flate2::Compression::default());
                enc.write_all(&raw).unwrap();
                enc.finish().unwrap();
            }
            ArchiveFormat::TarXz => {
                let mut enc = xz2::write::XzEncoder::new(output, 6);
                enc.write_all(&raw).unwrap();
                enc.finish().unwrap();
            }
            ArchiveFormat::Tar => unreachable!(),
        }
        let result = temp.path().join(format!("{name}-result"));
        unpack_archive(&compressed, &result, format).unwrap();
        assert_eq!(fs::read(result.join("pkg/bin")).unwrap(), b"data");
        let mut corrupted = fs::read(&compressed).unwrap();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0xff;
        let bad = temp.path().join(format!("{name}-bad.tar"));
        fs::write(&bad, corrupted).unwrap();
        let failed = temp.path().join(format!("{name}-bad-result"));
        assert!(unpack_archive(&bad, &failed, format).is_err());
        assert!(!failed.exists());
    }
    for (name, links, traversal) in [("link", true, false), ("escape", false, true)] {
        let src = temp.path().join(format!("{name}.tar"));
        let dst = temp.path().join(name);
        archive(&src, links, traversal);
        assert!(unpack_archive(&src, &dst, ArchiveFormat::Tar).is_err());
        assert!(!dst.exists());
    }
    assert!(!temp.path().join("escape!!").exists());
}

fn link_archive(path: &Path, links: &[(&str, &str)], hardlink: bool) {
    let file = fs::File::create(path).unwrap();
    let mut tar = tar::Builder::new(file);
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(4);
    header.set_cksum();
    tar.append_data(&mut header, "pkg/file", &b"data"[..])
        .unwrap();
    for (name, target) in links {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o777);
        header.set_size(0);
        header.set_entry_type(if hardlink {
            tar::EntryType::Link
        } else {
            tar::EntryType::Symlink
        });
        header.set_link_name(target).unwrap();
        header.set_cksum();
        tar.append_data(&mut header, name, std::io::empty())
            .unwrap();
    }
    tar.finish().unwrap();
}
#[test]
fn archive_links_are_confined_and_not_followed_during_extraction() {
    let temp = tempfile::tempdir().unwrap();
    let good = temp.path().join("good.tar");
    link_archive(&good, &[("pkg/link", "file"), ("top", "pkg/link")], false);
    let dst = temp.path().join("good");
    unpack_archive(&good, &dst, ArchiveFormat::Tar).unwrap();
    assert_eq!(fs::read(dst.join("top")).unwrap(), b"data");
    let hard = temp.path().join("hard.tar");
    link_archive(&hard, &[("pkg/hard", "pkg/file")], true);
    let dst = temp.path().join("hard");
    unpack_archive(&hard, &dst, ArchiveFormat::Tar).unwrap();
    assert_eq!(fs::read(dst.join("pkg/hard")).unwrap(), b"data");
    for (name, links) in [
        ("chain", vec![("a", "."), ("b", "a/../outside")]),
        ("nested", vec![("a", "."), ("a/b", "..")]),
        ("cycle", vec![("a", "b"), ("b", "a")]),
        ("absolute", vec![("a", "/etc/passwd")]),
    ] {
        let src = temp.path().join(format!("{name}.tar"));
        link_archive(&src, &links, false);
        let dst = temp.path().join(name);
        assert!(
            unpack_archive(&src, &dst, ArchiveFormat::Tar).is_err(),
            "{name}"
        );
        assert!(!dst.exists());
    }
}

#[test]
fn global_pax_comments_are_accepted_but_semantic_overrides_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    for (name, data, valid) in [
        ("comment", &b"16 comment=note\n"[..], true),
        ("path", &b"18 path=../escape\n"[..], false),
    ] {
        let path = temp.path().join(format!("{name}.tar"));
        let mut tar = tar::Builder::new(fs::File::create(&path).unwrap());
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::new(b'g'));
        header.set_cksum();
        tar.append_data(&mut header, "pax_global_header", data)
            .unwrap();
        let mut header = tar::Header::new_ustar();
        header.set_size(4);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "safe", &b"data"[..]).unwrap();
        tar.finish().unwrap();
        let result = unpack_archive(&path, &temp.path().join(name), ArchiveFormat::Tar);
        assert_eq!(result.is_ok(), valid, "{result:?}");
    }
}

#[test]
fn network_derivations_require_and_verify_a_single_fixed_output() {
    use ruix_common::{BuildPlan, BuilderRef, Derivation, Output, OutputRef};
    use std::{collections::BTreeMap, process::Command};
    let tmp = tempfile::tempdir().unwrap();
    let seed_file = tmp.path().join("fetcher");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fetch.rs");
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-C", "target-feature=+crt-static"])
            .arg(fixture)
            .arg("-o")
            .arg(&seed_file)
            .status()
            .unwrap()
            .success()
    );
    let seed_hash = sha256(&fs::read(&seed_file).unwrap());
    let mut store = Store::open(tmp.path().join("store")).unwrap();
    store
        .import_seed(&seed_file, &seed_hash, "fetcher")
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let mut drv = Derivation {
        network: true,
        name: "network-fetch".into(),
        system: "x86_64-unknown-linux-gnu".into(),
        builder: BuilderRef {
            input: "fetcher".into(),
            path: "self".into(),
        },
        args: vec![address.to_string()],
        env: BTreeMap::new(),
        inputs: BTreeMap::from([(
            "fetcher".into(),
            Input::Seed {
                sha256: seed_hash,
                name: "fetcher".into(),
            },
        )]),
        outputs: BTreeMap::from([(
            "out".into(),
            Output::Fixed {
                sha256: sha256(b"verified"),
            },
        )]),
        mounts: BTreeMap::new(),
        phases: vec![],
    };
    let make_plan = |d: &Derivation| BuildPlan {
        ir_version: 3,
        derivations: vec![d.clone()],
        roots: vec![OutputRef {
            id: d.id().unwrap(),
            output: "out".into(),
        }],
        sources: Default::default(),
        ..Default::default()
    };
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 256];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.0 200 OK\r\n\r\nverified")
            .unwrap();
    });
    let plan = make_plan(&drv);
    store.build(&plan, Path::new("/usr/bin/bwrap")).unwrap();
    server.join().unwrap();
    assert_eq!(
        fs::read(
            store
                .backing_path(&drv.output_path("out").unwrap())
                .unwrap()
        )
        .unwrap(),
        b"verified"
    );
    // A fixed-output mismatch never registers the downloaded bytes.
    let (url, server) = serve(b"wrong", "200 OK");
    drv.args = vec![
        url.trim_start_matches("http://")
            .trim_end_matches("/source")
            .into(),
    ];
    drv.name = "bad-network-fetch".into();
    assert!(
        store
            .build(&make_plan(&drv), Path::new("/usr/bin/bwrap"))
            .is_err()
    );
    server.join().unwrap();
    assert!(
        store
            .output_metadata(&drv.id().unwrap(), "out")
            .unwrap()
            .is_none()
    );
    // Ordinary builders cannot connect to the host loopback listener.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    drv.args = vec![listener.local_addr().unwrap().to_string()];
    drv.name = "offline-fetch".into();
    drv.network = false;
    assert!(
        store
            .build(&make_plan(&drv), Path::new("/usr/bin/bwrap"))
            .is_err()
    );
    drv.network = true;
    let mut old_version = plan.clone();
    old_version.ir_version = 2;
    assert!(old_version.validate().is_err());
    drv.outputs.insert("out".into(), Output::Ordinary);
    assert!(make_plan(&drv).validate().is_err());
    drv.outputs.insert(
        "out".into(),
        Output::Fixed {
            sha256: sha256(b"verified"),
        },
    );
    drv.outputs.insert(
        "other".into(),
        Output::Fixed {
            sha256: sha256(b"other"),
        },
    );
    assert!(make_plan(&drv).validate().is_err());
}

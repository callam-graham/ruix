use ruix_common::{BuildPlan, BuilderRef, Derivation, Input, Output, OutputRef, sha256};
use ruix_store::Store;
use std::{collections::BTreeMap, fs, net::TcpListener, path::Path, process::Command};
fn fixture() -> (tempfile::TempDir, String, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/seed.rs");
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
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let hash = sha256(&fs::read(&path).unwrap());
    if let Ok(expected) = std::env::var("RUIX_TEST_EXPECTED_SEED_SHA256") {
        assert_eq!(
            hash, expected,
            "fixture does not match the expected seed artifact"
        );
    }
    (dir, hash, path)
}
fn drv(seed: &Input, name: &str, args: &[&str], dep: Option<&Derivation>) -> Derivation {
    let mut inputs = BTreeMap::from([("seed".into(), seed.clone())]);
    if let Some(d) = dep {
        inputs.insert(
            "a".into(),
            Input::Derivation {
                id: d.id().unwrap(),
                output: "out".into(),
            },
        );
    }
    Derivation {
        network: false,
        name: name.into(),
        system: env!("RUIX_BUILD_PLATFORM").into(),
        builder: BuilderRef {
            input: "seed".into(),
            path: "self".into(),
        },
        args: args.iter().map(|s| s.to_string()).collect(),
        env: BTreeMap::new(),
        inputs,
        outputs: BTreeMap::from([("out".into(), Output::Ordinary)]),
        mounts: BTreeMap::new(),
        phases: vec![],
    }
}
fn plan(ds: &[Derivation], root: &Derivation) -> BuildPlan {
    let mut ds = ds.to_vec();
    ds.sort_by_key(|d| d.id().unwrap());
    BuildPlan {
        ir_version: 1,
        derivations: ds,
        roots: vec![OutputRef {
            id: root.id().unwrap(),
            output: "out".into(),
        }],
        sources: Default::default(),
        ..Default::default()
    }
}
#[test]
fn phase1_gate() {
    let (_fixture, hash, seed_file) = fixture();
    let tmp = tempfile::tempdir().unwrap();
    let bwrap = Path::new("/usr/bin/bwrap");
    assert!(
        bwrap.exists(),
        "Phase 1 requires bubblewrap and unprivileged Linux namespaces"
    );
    let seed = Input::Seed {
        sha256: hash.clone(),
        name: "fixture".into(),
    };
    let a = drv(&seed, "a", &["write-out", "hello"], None);
    let b = drv(&seed, "b", &["copy-in"], Some(&a));
    let p = plan(&[a.clone(), b.clone()], &b);
    let mut store = Store::open(tmp.path().join("store-one")).unwrap();
    assert!(
        store
            .import_seed(&seed_file, &"0".repeat(64), "fixture")
            .is_err()
    );
    store.import_seed(&seed_file, &hash, "fixture").unwrap();
    let report = store.build(&p, bwrap).unwrap();
    assert_eq!(report.built.len(), 2);
    let output = store
        .output_metadata(&b.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    assert_eq!(
        fs::read(store.backing_path(&output.path).unwrap()).unwrap(),
        b"hello"
    );
    let again = store.build(&p, bwrap).unwrap();
    // The root is already built, so its inputs are not even visited.
    assert_eq!(again.reused.len(), 1);
    assert!(again.built.is_empty());
    let a_changed = drv(&seed, "a", &["write-out", "different"], None);
    assert_ne!(a.id().unwrap(), a_changed.id().unwrap());
    let b_changed = drv(&seed, "b", &["copy-in"], Some(&a_changed));
    assert_ne!(b.id().unwrap(), b_changed.id().unwrap());
    let mut second = Store::open(tmp.path().join("store-two")).unwrap();
    second.import_seed(&seed_file, &hash, "fixture").unwrap();
    second.build(&p, bwrap).unwrap();
    let second_out = second
        .output_metadata(&b.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    assert_eq!(output.hash, second_out.hash);
    assert_eq!(
        fs::read(second.backing_path(&second_out.path).unwrap()).unwrap(),
        b"hello"
    );
    let private = tmp.path().join("host-private");
    fs::write(&private, b"secret").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    assert!(std::net::TcpStream::connect(&addr).is_ok());
    let probes = vec![
        drv(&seed, "no-host", &["read", private.to_str().unwrap()], None),
        drv(&seed, "no-net", &["connect", &addr], None),
        drv(&seed, "readonly", &["overwrite-in"], Some(&a)),
        drv(&seed, "failure", &["fail-after-output"], None),
    ];
    let refdrv = drv(&seed, "references", &["write-ref"], Some(&a));
    store
        .build(&plan(&[a.clone(), refdrv.clone()], &refdrv), bwrap)
        .unwrap();
    let refs = store
        .output_metadata(&refdrv.id().unwrap(), "out")
        .unwrap()
        .unwrap()
        .references;
    assert_eq!(refs, vec![a.output_path("out").unwrap()]);
    let ref_path = refdrv.output_path("out").unwrap();
    let closure = store.closure(std::slice::from_ref(&ref_path)).unwrap();
    assert_eq!(closure.len(), 2);
    assert!(closure.contains(&a.output_path("out").unwrap()) && closure.contains(&ref_path));
    assert!(store.closure(&["/ruix/store/missing".into()]).is_err());
    let tree = drv(&seed, "tree", &["write-tree"], None);
    store
        .build(&plan(std::slice::from_ref(&tree), &tree), bwrap)
        .unwrap();
    let treepath = store
        .backing_path(&tree.output_path("out").unwrap())
        .unwrap();
    assert_eq!(fs::read(treepath.join("file")).unwrap(), b"tree");
    assert_eq!(
        fs::read_link(treepath.join("link")).unwrap(),
        Path::new("file")
    );
    let mut multi = drv(&seed, "multi", &["write-two"], None);
    multi.outputs.insert(
        "dev".into(),
        Output::Fixed {
            sha256: sha256(b"two"),
        },
    );
    store
        .build(&plan(std::slice::from_ref(&multi), &multi), bwrap)
        .unwrap();
    assert!(
        store
            .output_metadata(&multi.id().unwrap(), "dev")
            .unwrap()
            .is_some()
    );
    let mut badfixed = multi.clone();
    badfixed.name = "badfixed".into();
    badfixed.outputs.insert(
        "dev".into(),
        Output::Fixed {
            sha256: "0".repeat(64),
        },
    );
    assert!(
        store
            .build(&plan(std::slice::from_ref(&badfixed), &badfixed), bwrap)
            .is_err()
    );
    assert!(
        store
            .output_metadata(&badfixed.id().unwrap(), "out")
            .unwrap()
            .is_none()
    );
    let unknown_path = format!("/ruix/store/{}-unknown", "a".repeat(52));
    let unknown = drv(&seed, "unknown-ref", &["write-out", &unknown_path], None);
    assert!(
        store
            .build(&plan(std::slice::from_ref(&unknown), &unknown), bwrap)
            .is_err()
    );
    assert!(
        store
            .output_metadata(&unknown.id().unwrap(), "out")
            .unwrap()
            .is_none()
    );
    let clean = drv(&seed, "clean-env", &["check-env"], None);
    store
        .build(&plan(std::slice::from_ref(&clean), &clean), bwrap)
        .unwrap();
    for probe in probes {
        let ds = if probe.name == "readonly" {
            vec![a.clone(), probe.clone()]
        } else {
            vec![probe.clone()]
        };
        assert!(
            store.build(&plan(&ds, &probe), bwrap).is_err(),
            "probe {} unexpectedly succeeded",
            probe.name
        );
        assert!(
            store
                .output_metadata(&probe.id().unwrap(), "out")
                .unwrap()
                .is_none()
        );
    }
    // Simulate objects and staging left by a crash before the database commit.
    let orphan = tmp.path().join("store-one/store/orphan");
    fs::write(&orphan, b"orphan").unwrap();
    let abandoned = tmp.path().join("store-one/staging/abandoned");
    fs::create_dir(&abandoned).unwrap();
    fs::write(abandoned.join("file"), b"partial").unwrap();
    drop(store);
    let store = Store::open(tmp.path().join("store-one")).unwrap();
    assert!(!orphan.exists() && !abandoned.exists());
    assert!(
        store
            .output_metadata(&b.id().unwrap(), "out")
            .unwrap()
            .is_some()
    );
    use std::os::unix::fs::PermissionsExt;
    let path = store.backing_path(&output.path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&path, b"tampered").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let mut store = store;
    assert!(store.build(&p, bwrap).is_err());
}

#[test]
fn store_lock_serializes_competing_processes_and_refuses_nonempty_root() {
    use std::{sync::mpsc, thread, time::Duration};
    let tmp = tempfile::tempdir().unwrap();
    let occupied = tmp.path().join("occupied");
    fs::create_dir(&occupied).unwrap();
    fs::write(occupied.join("keep"), b"data").unwrap();
    assert!(Store::open(&occupied).is_err());
    assert_eq!(fs::read(occupied.join("keep")).unwrap(), b"data");
    let root = tmp.path().join("locked");
    let first = Store::open(&root).unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (opened_tx, opened_rx) = mpsc::channel();
    let thread = thread::spawn(move || {
        started_tx.send(()).unwrap();
        let _second = Store::open(root).unwrap();
        opened_tx.send(()).unwrap();
    });
    started_rx.recv().unwrap();
    assert!(opened_rx.recv_timeout(Duration::from_millis(150)).is_err());
    drop(first);
    opened_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    thread.join().unwrap();
}

#[test]
fn competing_builds_publish_once_and_reuse() {
    use std::{
        sync::{Arc, Barrier},
        thread,
    };
    let (_fixture, hash, seed_file) = fixture();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("store");
    let seed = Input::Seed {
        sha256: hash.clone(),
        name: "fixture".into(),
    };
    let d = drv(&seed, "shared", &["write-out", "shared"], None);
    let plan = plan(std::slice::from_ref(&d), &d);
    {
        let mut store = Store::open(&root).unwrap();
        store.import_seed(&seed_file, &hash, "fixture").unwrap();
    }
    let barrier = Arc::new(Barrier::new(3));
    let mut workers = Vec::new();
    for _ in 0..2 {
        let root = root.clone();
        let plan = plan.clone();
        let barrier = barrier.clone();
        workers.push(thread::spawn(move || {
            barrier.wait();
            let mut store = Store::open(root).unwrap();
            store.build(&plan, Path::new("/usr/bin/bwrap")).unwrap()
        }));
    }
    barrier.wait();
    let reports: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert_eq!(reports.iter().map(|r| r.built.len()).sum::<usize>(), 1);
    assert_eq!(reports.iter().map(|r| r.reused.len()).sum::<usize>(), 1);
}

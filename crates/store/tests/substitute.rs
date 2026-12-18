//! Substitutes end to end: build and publish in one store, then substitute
//! into a fresh store (with no seeds) instead of building; tampering and
//! untrusted keys fall back to building.
use ruix_common::{BuildPlan, BuilderRef, Derivation, Input, Output, OutputRef, sha256};
use ruix_store::{Store, Substituter};
use ruix_substitute::keys::SecretKey;
use std::{collections::BTreeMap, fs, path::Path, process::Command};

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
                "opt-level=2"
            ])
            .arg(src)
            .arg("-o")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let hash = sha256(&fs::read(&path).unwrap());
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

/// `r` writes the store path of `a` into its output, so `r` refers to `a`.
fn chain(seed: &Input) -> (Derivation, Derivation, BuildPlan) {
    let a = drv(seed, "a", &["write-out", "hello"], None);
    let r = drv(seed, "r", &["write-ref"], Some(&a));
    let mut ds = vec![a.clone(), r.clone()];
    ds.sort_by_key(|d| d.id().unwrap());
    let plan = BuildPlan {
        ir_version: 1,
        derivations: ds,
        roots: vec![OutputRef {
            id: r.id().unwrap(),
            output: "out".into(),
        }],
        sources: Default::default(),
        ..Default::default()
    };
    (a, r, plan)
}

struct Published {
    _temp: tempfile::TempDir,
    _fixture: tempfile::TempDir,
    dir: std::path::PathBuf,
    key: SecretKey,
    seed: Input,
    seed_hash: String,
    seed_file: std::path::PathBuf,
}

fn publish() -> Published {
    let (fixture, seed_hash, seed_file) = fixture();
    let temp = tempfile::tempdir().unwrap();
    let seed = Input::Seed {
        sha256: seed_hash.clone(),
        name: "fixture".into(),
    };
    let (_, r, plan) = chain(&seed);
    let mut store = Store::open(temp.path().join("a")).unwrap();
    store
        .import_seed(&seed_file, &seed_hash, "fixture")
        .unwrap();
    let report = store.build(&plan, Path::new("/usr/bin/bwrap")).unwrap();
    assert_eq!(report.built.len(), 2);
    let root = store
        .output_metadata(&r.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    let key = SecretKey::generate("test-ci").unwrap();
    let dir = temp.path().join("cache");
    let written = store
        .publish(&[root.path.clone()], &key, &dir, 1 << 20)
        .unwrap();
    assert_eq!(written.len(), 2, "the root and its reference");
    // References first: a client never finds an output before its closure.
    assert_eq!(written[1], root.path);
    // `ruix publish --all` lists every registered output.
    let mut all = store.output_paths().unwrap();
    all.sort();
    let mut expected = written.clone();
    expected.sort();
    assert_eq!(all, expected);
    // Publishing again writes nothing new.
    let again = store
        .publish(&[written[0].clone()], &key, &dir, 1 << 20)
        .unwrap();
    assert!(again.is_empty());
    Published {
        _temp: temp,
        _fixture: fixture,
        dir,
        key,
        seed,
        seed_hash,
        seed_file,
    }
}

fn url(dir: &Path) -> Vec<String> {
    vec![format!("file://{}", dir.display())]
}

#[test]
fn a_fresh_store_substitutes_the_closure_without_seeds_or_builds() {
    let p = publish();
    let (a, r, plan) = chain(&p.seed);
    let temp = tempfile::tempdir().unwrap();
    // No seed imported: substitution must not need the build inputs.
    let mut store = Store::open(temp.path().join("b")).unwrap();
    let substituter = Substituter::new(url(&p.dir), vec![p.key.public()]).unwrap();
    let report = store
        .build_with(&plan, Path::new("/usr/bin/bwrap"), Some(&substituter))
        .unwrap();
    assert!(report.built.is_empty(), "{report:?}");
    assert_eq!(report.substituted, vec![r.id().unwrap()]);
    let root = store
        .output_metadata(&r.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    let dep = store
        .output_metadata(&a.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    assert_eq!(root.references, vec![dep.path.clone()]);
    // The substituted closure verifies like a built one.
    let closure = store.closure(&[root.path.clone()]).unwrap();
    assert_eq!(closure, {
        let mut v = vec![root.path, dep.path];
        v.sort();
        v
    });
    // A second build reuses everything.
    let again = store
        .build_with(&plan, Path::new("/usr/bin/bwrap"), Some(&substituter))
        .unwrap();
    assert_eq!(again.reused.len(), 1);
    assert!(again.built.is_empty() && again.substituted.is_empty());
}

#[test]
fn untrusted_or_tampered_substitutes_fall_back_to_building() {
    let p = publish();
    let (_, r, plan) = chain(&p.seed);
    // An impostor key with the same name is not trusted.
    let impostor = SecretKey::generate("test-ci").unwrap();
    for (trusted, tamper) in [(impostor.public(), false), (p.key.public(), true)] {
        if tamper {
            for entry in fs::read_dir(&p.dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none() {
                    let mut bytes = fs::read(&path).unwrap();
                    let last = bytes.len() - 1;
                    bytes[last] ^= 0xff;
                    fs::write(&path, bytes).unwrap();
                }
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("c")).unwrap();
        store
            .import_seed(&p.seed_file, &p.seed_hash, "fixture")
            .unwrap();
        let substituter = Substituter::new(url(&p.dir), vec![trusted]).unwrap();
        let report = store
            .build_with(&plan, Path::new("/usr/bin/bwrap"), Some(&substituter))
            .unwrap();
        assert!(report.substituted.is_empty(), "{report:?}");
        assert_eq!(report.built.len(), 2);
        assert!(
            store
                .output_metadata(&r.id().unwrap(), "out")
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn substitute_settings_are_validated() {
    let key = SecretKey::generate("k").unwrap();
    assert!(Substituter::new(vec!["ftp://example.org".into()], vec![key.public()]).is_err());
    assert!(
        Substituter::new(
            vec!["https://user:pw@example.org".into()],
            vec![key.public()]
        )
        .is_err()
    );
    assert!(Substituter::new(vec!["https://example.org".into()], vec![]).is_err());
    let text = format!("# comment\n\n{}\n", key.public().to_text());
    assert_eq!(
        Substituter::parse_trusted_keys(&text).unwrap(),
        vec![key.public()]
    );
}

#[test]
fn a_root_substituted_as_a_reference_is_reused_without_building_its_inputs() {
    // base -> a (copies base) -> r (refers to a); roots r, then a. r is
    // substituted first and a arrives as its reference; reaching root a
    // must then not realise base, which this store cannot build (no seed).
    let (_fixture, seed_hash, seed_file) = fixture();
    let seed = Input::Seed {
        sha256: seed_hash.clone(),
        name: "fixture".into(),
    };
    let base = drv(&seed, "base", &["write-out", "base"], None);
    let a = drv(&seed, "a", &["copy-in"], Some(&base));
    // Roots are processed in ID order: name r so that it comes first.
    let r = (0..)
        .map(|i| drv(&seed, &format!("r{i}"), &["write-ref"], Some(&a)))
        .find(|r| r.id().unwrap() < a.id().unwrap())
        .unwrap();
    let mut ds = vec![base.clone(), a.clone(), r.clone()];
    ds.sort_by_key(|d| d.id().unwrap());
    let root = |d: &Derivation| OutputRef {
        id: d.id().unwrap(),
        output: "out".into(),
    };
    let plan = BuildPlan {
        ir_version: 1,
        derivations: ds,
        roots: {
            let mut roots = vec![root(&r), root(&a)];
            roots.sort_by(|x, y| x.id.cmp(&y.id));
            roots
        },
        sources: Default::default(),
        ..Default::default()
    };
    let temp = tempfile::tempdir().unwrap();
    let mut source = Store::open(temp.path().join("a")).unwrap();
    source
        .import_seed(&seed_file, &seed_hash, "fixture")
        .unwrap();
    source.build(&plan, Path::new("/usr/bin/bwrap")).unwrap();
    let r_path = source
        .output_metadata(&r.id().unwrap(), "out")
        .unwrap()
        .unwrap()
        .path;
    let key = SecretKey::generate("test-ci").unwrap();
    let dir = temp.path().join("cache");
    source.publish(&[r_path], &key, &dir, 1 << 20).unwrap();
    let mut store = Store::open(temp.path().join("b")).unwrap();
    let substituter = Substituter::new(url(&dir), vec![key.public()]).unwrap();
    let report = store
        .build_with(&plan, Path::new("/usr/bin/bwrap"), Some(&substituter))
        .unwrap();
    assert!(report.built.is_empty(), "{report:?}");
    assert_eq!(report.substituted, vec![r.id().unwrap()]);
    assert_eq!(report.reused, vec![a.id().unwrap()]);
    assert!(
        store
            .output_metadata(&base.id().unwrap(), "out")
            .unwrap()
            .is_none()
    );
}

#[test]
fn add_paths_counts_paths_that_arrive_as_references() {
    let p = publish();
    let (a, r, _) = chain(&p.seed);
    let source = Store::open(p._temp.path().join("a")).unwrap();
    let path = |id: String| source.output_metadata(&id, "out").unwrap().unwrap().path;
    let (root, dep) = (path(r.id().unwrap()), path(a.id().unwrap()));
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("b")).unwrap();
    let substituter = Substituter::new(url(&p.dir), vec![p.key.public()]).unwrap();
    // The referrer first: its reference arrives while substituting it.
    let wanted = vec![root.clone(), dep.clone()];
    assert_eq!(store.add_paths(&wanted, &substituter).unwrap(), wanted);
    assert!(store.missing(&wanted).unwrap().is_empty());
    assert!(store.add_paths(&wanted, &substituter).unwrap().is_empty());
}

#[test]
fn verify_finds_corrupt_and_missing_outputs_and_repair_restores_them() {
    use std::os::unix::fs::PermissionsExt;
    let p = publish();
    let (a, r, plan) = chain(&p.seed);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("b");
    let mut store = Store::open(&root).unwrap();
    let substituter = Substituter::new(url(&p.dir), vec![p.key.public()]).unwrap();
    store
        .build_with(&plan, Path::new("/usr/bin/bwrap"), Some(&substituter))
        .unwrap();
    let clean = store.verify_store(None).unwrap();
    assert!(clean.corrupt.is_empty(), "{clean:?}");
    let path = |id: String| store.output_metadata(&id, "out").unwrap().unwrap().path;
    let (rp, ap) = (path(r.id().unwrap()), path(a.id().unwrap()));
    let backing = |p: &str| {
        root.join("store")
            .join(p.trim_start_matches("/ruix/store/"))
    };
    // Corrupt one output and delete the other.
    let file = backing(&rp);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&file, b"tampered").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    fs::remove_file(backing(&ap)).unwrap();
    let found = store.verify_store(None).unwrap();
    let mut corrupt: Vec<&str> = found.corrupt.iter().map(|(p, _)| p.as_str()).collect();
    corrupt.sort();
    let mut expected = vec![rp.as_str(), ap.as_str()];
    expected.sort();
    assert_eq!(corrupt, expected, "{found:?}");
    assert!(found.repaired.is_empty());
    // Repair from the trusted substitutes.
    let repaired = store
        .verify_store(Some(ruix_store::Repair {
            substituter: Some(&substituter),
            source_mirrors: &[],
        }))
        .unwrap();
    assert_eq!(repaired.repaired.len(), 2, "{repaired:?}");
    let again = store.verify_store(None).unwrap();
    assert!(again.corrupt.is_empty(), "{again:?}");
    assert_eq!(fs::read(backing(&ap)).unwrap(), b"hello");
}

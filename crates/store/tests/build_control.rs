//! Build settings at the store level: `keep_going` builds what does not
//! depend on a failure, and every built derivation keeps its log.
use ruix_common::{BuildPlan, BuilderRef, Derivation, Input, Output, OutputRef, sha256};
use ruix_store::{BuildSettings, Store};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn seed() -> (tempfile::TempDir, String, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/seed.rs");
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-C", "target-feature=+crt-static"])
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

fn plan(derivations: &[&Derivation], roots: &[&Derivation]) -> BuildPlan {
    let mut derivations: Vec<Derivation> = derivations.iter().map(|d| (*d).clone()).collect();
    derivations.sort_by_key(|d| d.id().unwrap());
    BuildPlan {
        ir_version: 1,
        derivations,
        roots: {
            let mut roots: Vec<OutputRef> = roots
                .iter()
                .map(|d| OutputRef {
                    id: d.id().unwrap(),
                    output: "out".into(),
                })
                .collect();
            roots.sort_by(|a, b| a.id.cmp(&b.id));
            roots
        },
        sources: Default::default(),
        ..Default::default()
    }
}

#[test]
fn keep_going_builds_what_does_not_depend_on_a_failure() {
    let (_fixture, hash, file) = seed();
    let seed = Input::Seed {
        sha256: hash.clone(),
        name: "fixture".into(),
    };
    let bad = drv(&seed, "bad", &["fail-after-output"], None);
    let after_bad = drv(&seed, "after-bad", &["copy-in"], Some(&bad));
    let good = drv(&seed, "good", &["write-out", "fine"], None);
    let p = plan(&[&bad, &after_bad, &good], &[&after_bad, &good]);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("s")).unwrap();
    store.import_seed(&file, &hash, "fixture").unwrap();
    let bwrap = Path::new("/usr/bin/bwrap");

    store.set_build_settings(BuildSettings {
        keep_going: true,
        ..BuildSettings::default()
    });
    let report = store.build(&p, bwrap).unwrap();
    assert_eq!(report.built, vec![good.id().unwrap()]);
    let failed: Vec<&str> = report.failed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(failed, vec![bad.id().unwrap()]);
    // Both attempted builds kept a log; the dependant never ran.
    assert!(store.build_log(&bad.id().unwrap()).unwrap().is_some());
    let good_out = store
        .output_metadata(&good.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    let log = store.build_log(&good_out.path).unwrap().unwrap();
    assert_eq!(log, store.log_path(&good.id().unwrap()));
    assert!(store.build_log(&after_bad.id().unwrap()).unwrap().is_none());

    // Without keep_going the failure fails the whole build.
    let mut strict = Store::open(temp.path().join("t")).unwrap();
    strict.import_seed(&file, &hash, "fixture").unwrap();
    assert!(strict.build(&p, bwrap).is_err());
}

/// With keep_going, a derivation that fails before its builder runs (a
/// source that cannot be fetched, an input that is not there) is reported
/// as failed too, not dropped silently.
#[test]
fn keep_going_reports_failures_before_the_builder() {
    let (_fixture, hash, file) = seed();
    let seed = Input::Seed {
        sha256: hash.clone(),
        name: "fixture".into(),
    };
    let absent = drv(&seed, "absent", &["write-out", "never"], None);
    let broken = drv(&seed, "broken", &["copy-in"], Some(&absent));
    let good = drv(&seed, "good", &["write-out", "fine"], None);
    let p = plan(&[&broken, &good], &[&broken, &good]);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("s")).unwrap();
    store.import_seed(&file, &hash, "fixture").unwrap();
    store.set_build_settings(BuildSettings {
        keep_going: true,
        ..BuildSettings::default()
    });
    let report = store.build(&p, Path::new("/usr/bin/bwrap")).unwrap();
    assert_eq!(report.built, vec![good.id().unwrap()]);
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert_eq!(report.failed[0].0, broken.id().unwrap());
    assert!(
        report.failed[0].1.contains("missing external input"),
        "{:?}",
        report.failed
    );
}

/// A build sees its inputs' run-time closures, as in Guix and Nix: here
/// `user` reads `c` through `a`, which refers to it, without declaring it.
#[test]
fn builds_see_the_run_time_closure_of_their_inputs() {
    let (_fixture, hash, file) = seed();
    let seed = Input::Seed {
        sha256: hash.clone(),
        name: "fixture".into(),
    };
    let c = drv(&seed, "c", &["write-out", "library"], None);
    let a = drv(&seed, "a", &["write-ref"], Some(&c));
    let c_path = c.output_path("out").unwrap();
    let user = drv(&seed, "user", &["copy-out", &c_path], Some(&a));
    let unrelated = drv(&seed, "unrelated", &["copy-out", &c_path], None);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("s")).unwrap();
    store.import_seed(&file, &hash, "fixture").unwrap();
    let bwrap = Path::new("/usr/bin/bwrap");
    store
        .build(&plan(&[&c, &a, &user], &[&user]), bwrap)
        .unwrap();
    let user_out = store
        .output_metadata(&user.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    assert_eq!(
        fs::read(store.backing_path(&user_out.path).unwrap()).unwrap(),
        b"library"
    );
    // `a` refers to `c`, so `c` is in its closure.
    let a_out = store
        .output_metadata(&a.id().unwrap(), "out")
        .unwrap()
        .unwrap();
    assert!(store.closure(&[a_out.path]).unwrap().contains(&c_path));
    // Without an input referring to it, `c` stays invisible.
    assert!(
        store
            .build(&plan(&[&c, &unrelated], &[&unrelated]), bwrap)
            .is_err()
    );
}

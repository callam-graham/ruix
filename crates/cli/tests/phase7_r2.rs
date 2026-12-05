//! Phase 7 R2 chain entry points (stage0 → Mes → TinyCC → … → GCC): each
//! evaluates deterministically to IR v5, pins every seed it uses as a
//! fetched upstream *source* archive, needs no network inside a build, and
//! has a closed seed closure. Building them needs network and hours, so
//! that is the gate procedure (bootstrap/test-source-chain.sh), not a test.
use std::{path::Path, process::Command};

const CHAINS: &[&str] = &[
    "mes.scm",
    "tcc.scm",
    "kaem-tools.scm",
    "musl-boot.scm",
    "musl-tools.scm",
    "binutils-boot.scm",
    "gcc-boot.scm",
    "gcc-deps.scm",
    "gcc-4.7.4.scm",
    "cross-x86_64.scm",
    "native-x86_64.scm",
    "r2.scm",
    "tools-x86_64.scm",
    "system-x86_64.scm",
    "linux-x86_64.scm",
    "r2-system.scm",
    "r3.scm",
    "r4-llvm.scm",
    "r4.scm",
    "r4-run.scm",
    "r4-1.91.1.scm",
    "r4-1.95.0.scm",
    "r4-llvm22.scm",
    "r4-1.98.1.scm",
    "r5.scm",
    "r6.scm",
];

fn chains_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scheme/chains")
}

fn eval(entry: &Path, ambient: &str) -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_ruix"))
        .args(["eval", entry.to_str().unwrap()])
        .env("RUIX_TEST_AMBIENT", ambient)
        .env("HOME", format!("/nonexistent/{ambient}"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}: {}",
        entry.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn r2_chains_are_deterministic_source_only_and_offline() {
    for chain in CHAINS {
        let entry = chains_dir().join(chain);
        let first = eval(&entry, "one");
        assert_eq!(first, eval(&entry, "two"), "{chain}: evaluation differs");
        let plan: ruix_common::BuildPlan = serde_json::from_slice(&first).unwrap();
        plan.validate().unwrap();
        assert_eq!(plan.ir_version, 5, "{chain}");
        for (name, source) in &plan.sources {
            assert_eq!(
                source.content, "source",
                "{chain}: {name} is not a source pin"
            );
            assert!(!source.urls.is_empty(), "{chain}: {name} has no URL");
        }
        for d in &plan.derivations {
            assert!(!d.network, "{chain}: {} uses the network", d.name);
            for input in d.inputs.values() {
                if let ruix_common::Input::Seed { name, sha256 }
                | ruix_common::Input::SeedTree { name, sha256 } = input
                {
                    let pin = plan
                        .sources
                        .get(name)
                        .unwrap_or_else(|| panic!("{chain}: seed {name} is not pinned"));
                    assert_eq!(&pin.sha256, sha256, "{chain}: {name}");
                }
            }
        }
    }
}

#[test]
fn r2_chain_seed_closures_have_no_external_inputs() {
    let store = tempfile::tempdir().unwrap();
    let missing = store.path().join("absent");
    for chain in CHAINS {
        let entry = chains_dir().join(chain);
        let out = Command::new(env!("CARGO_BIN_EXE_ruix"))
            .args(["seeds", "--json", entry.to_str().unwrap(), "--store"])
            .arg(&missing)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(doc["external_inputs"], serde_json::json!([]), "{chain}");
        assert!(!missing.exists(), "seeds must not create a store");
    }
}

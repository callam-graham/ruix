//! Reproducibility checks (roadmap Phase 17): `ruix build --check`
//! rebuilds a derivation in a scratch store holding only its inputs'
//! closure and compares the outputs' content hashes with the registered
//! ones; `ruix challenge` compares registered outputs with what substitute
//! servers sign for the same paths (`Substituter::claims`).

use crate::{Result, Store};
use ruix_common::{BuildPlan, Input, OutputRef};
use rusqlite::{OptionalExtension, params};
use std::path::Path;

/// A rebuilt output whose content differs from the registered one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    pub path: String,
    pub registered: String,
    pub rebuilt: String,
}

impl Store {
    /// The registered content hash of an output, by store path.
    pub fn output_hash(&self, path: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT hash FROM outputs WHERE path=?1",
                params![path],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Rebuild derivation `id` of `plan` (built here) in a scratch store
    /// next to this one and compare its outputs. Returns the outputs that
    /// differ (none when the build is reproducible).
    pub fn check_rebuild(&self, plan: &BuildPlan, id: &str, bwrap: &Path) -> Result<Vec<Mismatch>> {
        let d = plan
            .derivations
            .iter()
            .find(|d| d.id().ok().as_deref() == Some(id))
            .ok_or_else(|| crate::Error::Build(format!("{id} is not in the plan")))?;
        let mut inputs = Vec::new();
        for input in d.inputs.values() {
            match input {
                Input::Derivation { id, output } => {
                    let meta = self.output_metadata(id, output)?.ok_or_else(|| {
                        crate::Error::Build(format!("input {id}:{output} is not built"))
                    })?;
                    inputs.push(meta.path);
                }
                seed => inputs.push(seed.seed_path()?),
            }
        }
        let scratch = tempfile::Builder::new()
            .prefix("check-")
            .tempdir_in(self.root.join("staging"))?;
        let result = (|| {
            let mut check = Store::open(scratch.path().join("store"))?;
            check.set_build_settings(self.settings.clone());
            check.copy_closure_from(self, &inputs)?;
            let mut only = plan.clone();
            only.replacements.clear();
            only.restrict_to_roots(
                d.outputs
                    .keys()
                    .map(|output| OutputRef {
                        id: id.to_owned(),
                        output: output.clone(),
                    })
                    .collect(),
            )?;
            let report = check.build_with(&only, bwrap, None)?;
            if let Some((_, error)) = report.failed.first() {
                return Err(crate::Error::Build(format!(
                    "rebuild of {}: {error}",
                    d.name
                )));
            }
            let mut mismatches = Vec::new();
            for output in d.outputs.keys() {
                let registered = self.output_metadata(id, output)?.ok_or_else(|| {
                    crate::Error::Build(format!("{}:{output} is not built", d.name))
                })?;
                let rebuilt = check
                    .output_metadata(id, output)?
                    .ok_or_else(|| crate::Error::Build("rebuilt output missing".into()))?;
                if rebuilt.hash != registered.hash {
                    mismatches.push(Mismatch {
                        path: registered.path,
                        registered: registered.hash,
                        rebuilt: rebuilt.hash,
                    });
                }
            }
            Ok(mismatches)
        })();
        // Store objects are read-only: make the scratch store removable.
        make_writable(scratch.path());
        result
    }
}

fn make_writable(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::symlink_metadata(dir)
        && meta.is_dir()
    {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
}

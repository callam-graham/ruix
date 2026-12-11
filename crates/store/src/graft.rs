//! Grafts that reach dependants (roadmap Phase 17), after Guix's
//! cumulative grafts.
//!
//! A replacement maps a replaced output's store path to its replacement's
//! (equally long). After a build, each root is checked through its outputs'
//! recorded run-time references: an output that refers, directly or
//! through other outputs, to a replaced path is grafted, by the `graft`
//! builtin, onto the replacement and onto the grafts of the outputs it
//! refers to. Dependencies are grafted first and each once. A graft
//! derivation keeps the original's name and output name, so its store
//! path is as long as the original's. Seeds and outputs that refer to no
//! replaced path are left as they are.

use crate::{Error, Result, Store};
use ruix_common::{BUILTIN_BUILDER, BuildPlan, BuilderRef, Derivation, Input, Output, OutputRef};
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

impl Store {
    /// The derivation, output name and references of a registered output.
    fn output_row(&self, path: &str) -> Result<Option<(String, String, Vec<String>)>> {
        let row: Option<(String, String, String)> = self
            .db
            .query_row(
                "SELECT derivation, name, refs FROM outputs WHERE path=?1",
                params![path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(id, name, refs)| {
            let refs: Vec<String> = serde_json::from_str(&refs)
                .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?;
            Ok((id, name, refs))
        })
        .transpose()
    }

    /// Apply `plan`'s replacements to `roots` (store paths of its built
    /// outputs): each root's final path, grafted when its run-time closure
    /// holds a replaced output. Replacements whose old output was never
    /// built here are skipped (it is in no closure).
    pub fn apply_replacements(
        &mut self,
        plan: &BuildPlan,
        roots: &[String],
        bwrap: &Path,
    ) -> Result<BTreeMap<String, String>> {
        let mut replacements = BTreeMap::new();
        for r in &plan.replacements {
            let Some(old) = self.output_metadata(&r.old.id, &r.old.output)? else {
                continue;
            };
            let new = self
                .output_metadata(&r.new.id, &r.new.output)?
                .ok_or_else(|| Error::Build(format!("replacement of {} is not built", old.path)))?;
            replacements.insert(old.path, new.path);
        }
        if replacements.is_empty() {
            return Ok(roots.iter().map(|r| (r.clone(), r.clone())).collect());
        }
        let finals = self.graft_closure(roots, &replacements, bwrap)?;
        for (root, grafted) in &finals {
            if root != grafted {
                eprintln!("ruix: grafted {root} -> {grafted}");
            }
        }
        Ok(finals)
    }

    /// Graft every root (a store path) whose run-time closure holds a
    /// replaced path. `replacements` maps replaced paths to their
    /// replacements, which must be built. Returns each root's final path
    /// (itself when nothing it refers to is replaced).
    pub fn graft_closure(
        &mut self,
        roots: &[String],
        replacements: &BTreeMap<String, String>,
        bwrap: &Path,
    ) -> Result<BTreeMap<String, String>> {
        for (old, new) in replacements {
            if old.len() != new.len() {
                return Err(Error::Build(format!(
                    "replacement {new} of {old}: the store paths differ in length"
                )));
            }
            if self.output_row(new)?.is_none() {
                return Err(Error::Build(format!("replacement {new} is not built")));
            }
        }
        let mut memo = BTreeMap::new();
        let mut finals = BTreeMap::new();
        for root in roots {
            let path =
                self.graft_path(root, replacements, &mut memo, &mut BTreeSet::new(), bwrap)?;
            finals.insert(root.clone(), path);
        }
        Ok(finals)
    }

    fn graft_path(
        &mut self,
        path: &str,
        replacements: &BTreeMap<String, String>,
        memo: &mut BTreeMap<String, String>,
        active: &mut BTreeSet<String>,
        bwrap: &Path,
    ) -> Result<String> {
        if let Some(done) = memo.get(path) {
            return Ok(done.clone());
        }
        if let Some(new) = replacements.get(path) {
            memo.insert(path.to_owned(), new.clone());
            return Ok(new.clone());
        }
        let Some((id, output, refs)) = self.output_row(path)? else {
            // A seed: never replaced.
            memo.insert(path.to_owned(), path.to_owned());
            return Ok(path.to_owned());
        };
        if !active.insert(path.to_owned()) {
            return Err(Error::Build(format!("reference cycle through {path}")));
        }
        let mut pairs = Vec::new();
        for reference in refs.iter().filter(|r| *r != path) {
            let grafted = self.graft_path(reference, replacements, memo, active, bwrap)?;
            if grafted != *reference {
                pairs.push((reference.clone(), grafted));
            }
        }
        active.remove(path);
        if pairs.is_empty() {
            memo.insert(path.to_owned(), path.to_owned());
            return Ok(path.to_owned());
        }
        let grafted = self.build_graft(path, &id, &output, &pairs, bwrap)?;
        memo.insert(path.to_owned(), grafted.clone());
        Ok(grafted)
    }

    /// Build the graft of `path` (output `output` of derivation `id`) with
    /// the reference replacements `pairs`.
    fn build_graft(
        &mut self,
        path: &str,
        id: &str,
        output: &str,
        pairs: &[(String, String)],
        bwrap: &Path,
    ) -> Result<String> {
        // `/ruix/store/<hash>-<name>-<output>`: keep name and output.
        let base = path.trim_start_matches("/ruix/store/");
        let name = base
            .split_once('-')
            .map(|(_, rest)| rest)
            .and_then(|rest| rest.strip_suffix(&format!("-{output}")))
            .ok_or_else(|| Error::Build(format!("unexpected store path {path}")))?;
        let mut inputs = BTreeMap::from([(
            "original".to_owned(),
            Input::Derivation {
                id: id.to_owned(),
                output: output.to_owned(),
            },
        )]);
        for (i, (old, new)) in pairs.iter().enumerate() {
            for (label, reference) in [(format!("old-{i}"), old), (format!("new-{i}"), new)] {
                let (rid, routput, _) = self.output_row(reference)?.ok_or_else(|| {
                    Error::Build(format!(
                        "graft of {path}: {reference} is not a built output"
                    ))
                })?;
                inputs.insert(
                    label,
                    Input::Derivation {
                        id: rid,
                        output: routput,
                    },
                );
            }
        }
        let derivation = Derivation {
            network: false,
            name: name.to_owned(),
            system: env!("RUIX_BUILD_PLATFORM").to_owned(),
            builder: BuilderRef {
                input: BUILTIN_BUILDER.into(),
                path: "graft".into(),
            },
            args: Vec::new(),
            env: BTreeMap::new(),
            inputs,
            outputs: BTreeMap::from([(output.to_owned(), Output::Ordinary)]),
            mounts: BTreeMap::new(),
            phases: Vec::new(),
        };
        let graft_id = derivation.id()?;
        let grafted = derivation.output_path(output)?;
        let plan = BuildPlan {
            ir_version: 5,
            roots: vec![OutputRef {
                id: graft_id,
                output: output.to_owned(),
            }],
            derivations: vec![derivation],
            ..Default::default()
        };
        let report = self.build_with(&plan, bwrap, None)?;
        if let Some((_, error)) = report.failed.first() {
            return Err(Error::Build(format!("graft of {path}: {error}")));
        }
        Ok(grafted)
    }
}

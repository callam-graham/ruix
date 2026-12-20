use super::{Error, Result, Store, hash_file};
use ruix_common::{BuildPlan, Derivation, Input, Output};
use rusqlite::{OptionalExtension, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};

/// How builds run: time limits, cancellation, and what is kept after a
/// failure. The default has no limits.
#[derive(Debug, Clone, Default)]
pub struct BuildSettings {
    /// Kill a build after this long without output.
    pub max_silent: Option<std::time::Duration>,
    /// Kill a build after this long in total.
    pub timeout: Option<std::time::Duration>,
    /// Stop building when this becomes true.
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Keep a failed build's tree for inspection.
    pub keep_failed: bool,
    /// After a failure, keep building what does not depend on it.
    pub keep_going: bool,
    /// Source mirrors, tried when a source's own URLs fail: URL templates
    /// with `{sha256}` (the pinned hash) and `{prefix}` (its first hex
    /// digit), for example
    /// `https://github.com/o/r/releases/download/sources-{prefix}/{sha256}`.
    /// The bytes must still match the pinned hash.
    pub source_mirrors: Vec<String>,
    /// The `ruix` executable to unpack archives with, inside the build
    /// sandbox (`ruix unpack-source`). Without it, archives are unpacked
    /// in this process.
    pub unpack_tool: Option<PathBuf>,
}

/// A mirror template filled in for `sha256`.
pub fn mirror_url(template: &str, sha256: &str) -> String {
    template
        .replace("{sha256}", sha256)
        .replace("{prefix}", &sha256[..1.min(sha256.len())])
}

#[derive(Debug, Clone)]
pub struct OutputMetadata {
    pub path: String,
    pub hash: String,
    pub references: Vec<String>,
}
#[derive(Debug, Default)]
pub struct BuildReport {
    pub built: Vec<String>,
    pub reused: Vec<String>,
    /// Derivations whose outputs were downloaded as signed substitutes.
    pub substituted: Vec<String>,
    /// With `keep_going`, the derivations that failed, with the error.
    pub failed: Vec<(String, String)>,
}

impl Store {
    /// Set how this handle's builds run.
    pub fn set_build_settings(&mut self, settings: BuildSettings) {
        self.settings = settings;
    }

    /// Where the build log of derivation `id` is kept.
    pub fn log_path(&self, id: &str) -> PathBuf {
        self.root.join("logs").join(format!("{id}.log"))
    }

    /// The kept build log for a derivation ID or one of its output paths.
    pub fn build_log(&self, item: &str) -> Result<Option<PathBuf>> {
        let id = if item.starts_with("/ruix/store/") {
            match self
                .db
                .query_row(
                    "SELECT derivation FROM outputs WHERE path=?1",
                    params![item],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                Some(id) => id,
                None => return Ok(None),
            }
        } else {
            item.to_owned()
        };
        if !id.bytes().all(|b| b.is_ascii_hexdigit()) || id.len() != 64 {
            return Err(Error::Build(format!(
                "not a derivation ID or store path: {item}"
            )));
        }
        let path = self.log_path(&id);
        Ok(path.exists().then_some(path))
    }

    /// Recover after interruption while holding the exclusive store lock. Only
    /// registered objects survive; no other process may use the backing store.
    pub(super) fn recover(&self) -> Result<()> {
        let mut registered = BTreeSet::new();
        for table in ["seeds", "outputs", "generations"] {
            let mut q = self.db.prepare(&format!("SELECT path FROM {table}"))?;
            for row in q.query_map([], |r| r.get::<_, String>(0))? {
                registered.insert(row?);
            }
        }
        for entry in fs::read_dir(self.root.join("store"))? {
            let entry = entry?;
            let name = entry.file_name();
            let logical = format!("/ruix/store/{}", name.to_string_lossy());
            if !registered.contains(&logical) {
                remove_tree(&entry.path())?;
            }
        }
        for entry in fs::read_dir(self.root.join("staging"))? {
            remove_tree(&entry?.path())?;
        }
        // A generation root whose object or row did not survive (a crash
        // before the generation's transaction committed) is removed.
        let roots = self.root.join("gc-roots");
        if roots.is_dir() {
            let mut generations = BTreeSet::new();
            let mut q = self.db.prepare("SELECT id FROM generations")?;
            for row in q.query_map([], |r| r.get::<_, String>(0))? {
                generations.insert(row?);
            }
            for entry in fs::read_dir(&roots)? {
                let entry = entry?;
                if !entry.file_type()?.is_symlink() {
                    continue;
                }
                // A registered generation keeps its root even when the link
                // dangles (for example after the store directory moved);
                // GC then reports it instead of silently unrooting it.
                let id = entry.file_name().to_string_lossy().into_owned();
                if id.starts_with('.') || !generations.contains(&id) {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }
    /// The graft that produced `path`, if any: the original output and
    /// the (old, new) replacements.
    pub fn graft_of(&self, path: &str) -> Result<Option<(String, Vec<(String, String)>)>> {
        if !self.has_table("grafts")? {
            return Ok(None);
        }
        let row: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT original, replacements FROM grafts WHERE path=?1",
                params![path],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(original, pairs)| {
            let pairs = serde_json::from_str(&pairs)
                .map_err(|e| Error::Build(format!("invalid graft record: {e}")))?;
            Ok((original, pairs))
        })
        .transpose()
    }

    pub fn output_metadata(&self, id: &str, name: &str) -> Result<Option<OutputMetadata>> {
        let row: Option<(String, String, String)> = self
            .db
            .query_row(
                "SELECT path, hash, refs FROM outputs WHERE derivation=?1 AND name=?2",
                params![id, name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(path, hash, refs)| {
            Ok(OutputMetadata {
                path,
                hash,
                references: serde_json::from_str(&refs)
                    .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?,
            })
        })
        .transpose()
    }
    /// Return the complete registered runtime-reference closure of the roots.
    /// Every object is checked before it is included; build-time inputs which
    /// are not referenced by output bytes are deliberately excluded.
    pub fn closure(&self, roots: &[String]) -> Result<Vec<String>> {
        let mut pending: BTreeSet<String> = roots.iter().cloned().collect();
        let mut visited = BTreeSet::new();
        while let Some(logical) = pending.pop_first() {
            if !visited.insert(logical.clone()) {
                continue;
            }
            let seed: Option<(String, String)> = self
                .db
                .query_row(
                    "SELECT sha256, name FROM seeds WHERE path=?1",
                    params![logical],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((sha256, name)) = seed {
                let input = Input::Seed { sha256, name };
                if input.seed_path()? != logical {
                    return Err(Error::Build(format!(
                        "inconsistent seed metadata: {logical}"
                    )));
                }
                self.verify_seed(&input)?;
                continue;
            }
            let output: Option<(String, String)> = self
                .db
                .query_row(
                    "SELECT hash, refs FROM outputs WHERE path=?1",
                    params![logical],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (expected, refs) = output
                .ok_or_else(|| Error::Build(format!("unregistered closure object: {logical}")))?;
            let path = self.backing_path(&logical)?;
            verify_read_only(&path)?;
            if content_hash(&path)? != expected {
                return Err(Error::Build(format!(
                    "registered output {logical} is corrupt (ruix store verify --repair)"
                )));
            }
            let refs: Vec<String> = serde_json::from_str(&refs)
                .map_err(|e| Error::Build(format!("invalid reference metadata: {e}")))?;
            for reference in refs {
                if !visited.contains(&reference) {
                    pending.insert(reference);
                }
            }
        }
        Ok(visited.into_iter().collect())
    }

    /// Validate the whole graph and every seed before executing anything.
    pub fn build(&mut self, plan: &BuildPlan, bwrap: &Path) -> Result<BuildReport> {
        self.build_with(plan, bwrap, None)
    }
    /// As `build`, first trying to download each missing derivation's
    /// outputs from `substituter` (falling back to building them).
    pub fn build_with(
        &mut self,
        plan: &BuildPlan,
        bwrap: &Path,
        substituter: Option<&crate::Substituter>,
    ) -> Result<BuildReport> {
        self.writable()?;
        plan.validate()?;
        let all: BTreeMap<String, &Derivation> = plan
            .derivations
            .iter()
            .map(|d| Ok((d.id()?, d)))
            .collect::<std::result::Result<_, ruix_common::Error>>()?;
        for d in &plan.derivations {
            if d.system != env!("RUIX_BUILD_PLATFORM") {
                return Err(Error::Build(format!(
                    "{}: build platform {} differs from {}",
                    d.name,
                    d.system,
                    env!("RUIX_BUILD_PLATFORM")
                )));
            }
        }
        // IR v5: fetch pinned sources the store does not hold yet. The
        // orchestrator downloads and verifies them by SHA-256 itself, so
        // only the fixed seed bytes ever enter a build sandbox. With
        // substitutes, this happens per derivation, only for those that are
        // built (build_one), so substituted outputs need no sources.
        if substituter.is_none() {
            // Only the derivations the roots need (a plan may declare more)
            // and that are not built yet.
            let mut seen = BTreeSet::new();
            let mut needed = BTreeSet::new();
            let mut pending: Vec<&str> = plan.roots.iter().map(|r| r.id.as_str()).collect();
            while let Some(id) = pending.pop() {
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                if let Some(d) = all.get(id)
                    && self.registered_outputs(id, d)? != d.outputs.len()
                {
                    needed.insert(id.to_owned());
                    for input in d.inputs.values() {
                        if let Input::Derivation { id, .. } = input {
                            pending.push(id);
                        }
                    }
                }
            }
            for d in &plan.derivations {
                if needed.contains(&d.id()?) {
                    self.prepare_seeds(d, plan, bwrap)?;
                }
            }
        }
        let mut report = BuildReport::default();
        let mut done = BTreeSet::new();
        for root in &plan.roots {
            let result = self.build_one(
                &root.id,
                plan,
                &all,
                &mut done,
                &mut report,
                bwrap,
                substituter,
            );
            if let Err(e) = result {
                if !self.settings.keep_going || matches!(e, Error::Cancelled) {
                    return Err(e);
                }
            }
        }
        Ok(report)
    }
    /// Fetch the declared sources `d` uses that the store lacks, then
    /// verify all of its seeds.
    fn prepare_seeds(&mut self, d: &Derivation, plan: &BuildPlan, bwrap: &Path) -> Result<()> {
        for input in d.inputs.values() {
            if let Input::SeedTree { sha256, name } = input
                && let Some(source) = plan.sources.get(name)
                && source.sha256 == *sha256
                && let Some(git) = &source.git
            {
                self.fetch_git_source(name, sha256, git, bwrap)?;
            }
        }
        for input in d.inputs.values() {
            if let Input::Seed { sha256, name } = input
                && let Some(source) = plan.sources.get(name)
                && source.sha256 == *sha256
                && self.seed_record(&input.seed_path()?)?.is_none()
            {
                self.fetch_declared_source(name, source)?;
            }
        }
        for input in d.inputs.values() {
            if matches!(input, Input::Seed { .. } | Input::SeedTree { .. }) {
                self.verify_seed(input)?;
            }
        }
        Ok(())
    }
    /// Try each declared URL in order until one yields the pinned bytes.
    /// URLs that failed transiently (see [`Error::is_transient`]) are tried
    /// again in later rounds, after [`fetch_retry_delays`].
    fn fetch_declared_source(
        &mut self,
        name: &str,
        source: &ruix_common::SourceSpec,
    ) -> Result<()> {
        let content = crate::SeedContent::parse(&source.content).ok_or_else(|| {
            Error::Build(format!("source {name}: unknown content {}", source.content))
        })?;
        let mut pending: Vec<&String> = source.urls.iter().collect();
        let mut failures = Vec::new();
        let mut delays = fetch_retry_delays().into_iter();
        let mut first_round = true;
        loop {
            let mut retry = Vec::new();
            for url in pending {
                match self.fetch_source_with(url, &source.sha256, name, content) {
                    Ok(path) => {
                        eprintln!("ruix: fetched {name} from {url} as {path}");
                        return Ok(());
                    }
                    Err(e) => {
                        if e.is_transient() {
                            retry.push(url);
                        }
                        failures.push(format!("{url}: {e}"));
                    }
                }
            }
            // Before waiting to retry upstream, try the mirrors once.
            if first_round && !retry.is_empty() && !self.settings.source_mirrors.is_empty() {
                first_round = false;
                if self.fetch_from_mirrors(name, source, content, &mut failures)? {
                    return Ok(());
                }
            }
            let Some(delay) = delays.next().filter(|_| !retry.is_empty()) else {
                break;
            };
            eprintln!(
                "ruix: source {name}: retrying {} URL(s) in {}s",
                retry.len(),
                delay.as_secs()
            );
            std::thread::sleep(delay);
            pending = retry;
        }
        // Upstream is gone or broken: the mirrors hold the same bytes,
        // named by their hash.
        if first_round && self.fetch_from_mirrors(name, source, content, &mut failures)? {
            return Ok(());
        }
        Err(Error::Build(format!(
            "source {name}: no URL yielded the pinned bytes ({})",
            failures.join("; ")
        )))
    }
    /// Try every source mirror for `source`; true if one had the bytes.
    fn fetch_from_mirrors(
        &mut self,
        name: &str,
        source: &ruix_common::SourceSpec,
        content: crate::SeedContent,
        failures: &mut Vec<String>,
    ) -> Result<bool> {
        for template in &self.settings.source_mirrors.clone() {
            let url = mirror_url(template, &source.sha256);
            match self.fetch_source_with(&url, &source.sha256, name, content) {
                Ok(path) => {
                    eprintln!("ruix: fetched {name} from the mirror {url} as {path}");
                    return Ok(true);
                }
                Err(e) => failures.push(format!("{url}: {e}")),
            }
        }
        Ok(false)
    }
    #[allow(clippy::too_many_arguments)]
    fn build_one(
        &mut self,
        id: &str,
        plan: &BuildPlan,
        all: &BTreeMap<String, &Derivation>,
        done: &mut BTreeSet<String>,
        report: &mut BuildReport,
        bwrap: &Path,
        substituter: Option<&crate::Substituter>,
    ) -> Result<()> {
        if done.contains(id) {
            return Ok(());
        }
        if let Some((_, error)) = report.failed.iter().find(|(f, _)| f == id) {
            return Err(Error::Build(format!("{id} failed earlier: {error}")));
        }
        if self
            .settings
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(Error::Cancelled);
        }
        let d = all[id];
        // A substituted output needs only its runtime references, not its
        // build inputs, so with substitutes, a derivation whose outputs are
        // all registered (for example substituted as another's reference)
        // is reused, and one whose outputs are not is substituted, before
        // its inputs are realised.
        // A derivation whose outputs are all registered is reused without
        // realising its inputs.
        if self.registered_outputs(id, d)? == d.outputs.len() {
            report.reused.push(id.into());
            done.insert(id.into());
            return Ok(());
        }
        if let Some(substituter) = substituter {
            if self.substitute_derivation(id, d, substituter) {
                report.substituted.push(id.into());
                done.insert(id.into());
                return Ok(());
            }
        }
        let mut dependency_failed = None;
        for input in d.inputs.values() {
            if let Input::Derivation { id, .. } = input
                && all.contains_key(id)
                && let Err(e) = self.build_one(id, plan, all, done, report, bwrap, substituter)
            {
                if !self.settings.keep_going || matches!(e, Error::Cancelled) {
                    return Err(e);
                }
                dependency_failed.get_or_insert(e);
            }
        }
        if let Some(e) = dependency_failed {
            return Err(e);
        }
        // Every error from here on is this derivation's own: recorded, so
        // that with keep_going it is reported rather than lost.
        let result = self.realise(id, d, plan, all, done, report, bwrap, substituter);
        if let Err(e) = &result
            && !matches!(e, Error::Cancelled)
            && !report.failed.iter().any(|(f, _)| f == id)
        {
            report.failed.push((id.to_owned(), e.to_string()));
        }
        result
    }

    /// Realise derivation `id`, whose input derivations are realised:
    /// reuse its registered outputs, or fetch its sources and build it.
    #[allow(clippy::too_many_arguments)]
    fn realise(
        &mut self,
        id: &str,
        d: &Derivation,
        plan: &BuildPlan,
        all: &BTreeMap<String, &Derivation>,
        done: &mut BTreeSet<String>,
        report: &mut BuildReport,
        bwrap: &Path,
        substituter: Option<&crate::Substituter>,
    ) -> Result<()> {
        for input in d.inputs.values() {
            if let Input::Derivation {
                id: dependency,
                output,
            } = input
                && !all.contains_key(dependency)
                && self.output_metadata(dependency, output)?.is_none()
            {
                return Err(Error::Build(format!(
                    "missing external input {dependency}/{output}"
                )));
            }
        }
        let existing = self.registered_outputs(id, d)?;
        if existing == d.outputs.len() {
            report.reused.push(id.into());
            done.insert(id.into());
            return Ok(());
        }
        if existing != 0 {
            return Err(Error::Build(format!("incomplete registration for {id}")));
        }
        if substituter.is_some() {
            self.prepare_seeds(d, plan, bwrap)?;
        }
        self.build_new(id, d, all, report, bwrap)?;
        done.insert(id.into());
        Ok(())
    }

    /// Build derivation `id`, whose inputs are all present, and register
    /// its outputs.
    fn build_new(
        &mut self,
        id: &str,
        d: &Derivation,
        all: &BTreeMap<String, &Derivation>,
        report: &mut BuildReport,
        bwrap: &Path,
    ) -> Result<()> {
        let temp = if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
            tempfile::Builder::new()
                .prefix("build-")
                .disable_cleanup(true)
                .tempdir_in(self.root.join("staging"))?
        } else {
            tempfile::Builder::new()
                .prefix("build-")
                .tempdir_in(self.root.join("staging"))?
        };
        let scratch = temp.path().join("store");
        fs::create_dir(&scratch)?;
        let mut mounts = BTreeMap::<String, PathBuf>::new();
        let mut labels = BTreeMap::new();
        for (label, input) in &d.inputs {
            let (logical, host) = match input {
                Input::Seed { .. } => (input.seed_path()?, self.verify_seed(input)?),
                Input::SeedTree { .. } => (input.seed_path()?, self.verify_seed(input)?),
                Input::Derivation { id, output } => {
                    let meta = self.output_metadata(id, output)?.ok_or_else(|| {
                        Error::Build(format!("missing built input {id}/{output}"))
                    })?;
                    let host = self.backing_path(&meta.path)?;
                    // In-plan inputs were verified when reused or just built;
                    // an external input is checked here before it is mounted.
                    if !all.contains_key(id) {
                        verify_read_only(&host)?;
                        if content_hash(&host)? != meta.hash {
                            return Err(Error::Build(format!(
                                "registered input {} is corrupt (ruix store verify --repair)",
                                meta.path
                            )));
                        }
                    }
                    (meta.path, host)
                }
            };
            mounts.insert(logical.clone(), host);
            labels.insert(label.clone(), logical);
        }
        // A built input's run-time references come with it, as in Guix and
        // Nix: a Python linked against zlib needs zlib to run, wherever it
        // is used. They are mounted read-only, without labels.
        let built: Vec<String> = d
            .inputs
            .iter()
            .filter(|(_, input)| matches!(input, Input::Derivation { .. }))
            .filter_map(|(label, _)| labels.get(label).cloned())
            .collect();
        if !d.is_builtin() && !built.is_empty() {
            for path in self.closure(&built)? {
                if !mounts.contains_key(&path) {
                    let host = self.backing_path(&path)?;
                    mounts.insert(path, host);
                }
            }
        }
        if d.is_builtin() {
            run_builtin(d, &mounts, &labels, &scratch, bwrap, &self.settings)
                .map_err(|e| Error::Build(format!("{} ({id}): {e}", d.name)))?;
            if d.builder.path == "graft" {
                // Recorded for `ruix system describe`.
                let mut pairs = Vec::new();
                for i in 0.. {
                    match (
                        labels.get(&format!("old-{i}")),
                        labels.get(&format!("new-{i}")),
                    ) {
                        (Some(old), Some(new)) => pairs.push((old.clone(), new.clone())),
                        _ => break,
                    }
                }
                self.db.execute(
                    "INSERT OR REPLACE INTO grafts(path,original,replacements) VALUES (?1,?2,?3)",
                    params![
                        d.output_path("out")?,
                        labels.get("original").cloned().unwrap_or_default(),
                        serde_json::to_string(&pairs).map_err(|e| Error::Build(e.to_string()))?
                    ],
                )?;
            }
        } else {
            let log = self.log_path(id);
            let _ = fs::remove_file(&log);
            let control = ruix_builder::Control {
                max_silent: self.settings.max_silent,
                timeout: self.settings.timeout,
                cancel: self.settings.cancel.clone(),
                log: Some(log.clone()),
                keep_failed: self.settings.keep_failed,
            };
            ruix_builder::run_controlled(d, &mounts, &labels, &scratch, bwrap, &control).map_err(
                |e| match e {
                    ruix_builder::Error::Cancelled => Error::Cancelled,
                    e => Error::Build(format!("{} ({id}): {e}; log: {}", d.name, log.display())),
                },
            )?;
        }
        // Audit executable ELF files in each produced output against the same
        // declared input/runtime-mount view used by the builder. This is only
        // meaningful for phase derivations: their outputs were produced by
        // commands linked under this derivation's declared runtime view.
        // Helper derivations (unpack, sysroot assembly, profile assembly,
        // generic runners) move or compile data that is executed later by
        // consumers declaring their own runtime mounts, so auditing here
        // would demand resolution in a context that never executes them.
        if !d.phases.is_empty() {
            for name in d.outputs.keys() {
                let path = scratch.join(d.output_path(name)?.trim_start_matches("/ruix/store/"));
                audit_output_elf(&path, &mounts, &labels, d)?;
            }
        }
        let mut candidates: BTreeSet<String> = mounts.keys().cloned().collect();
        // Record references to all already-registered objects, including paths
        // embedded in bytes without being a direct build input, and bare
        // hash parts (relative symlinks, $ORIGIN-relative RUNPATHs).
        for table in ["seeds", "outputs"] {
            let mut query = self.db.prepare(&format!("SELECT path FROM {table}"))?;
            for row in query.query_map([], |r| r.get::<_, String>(0))? {
                candidates.insert(row?);
            }
        }
        for name in d.outputs.keys() {
            candidates.insert(d.output_path(name)?);
        }
        let scan_candidates = Candidates::new(&candidates);
        let expected: BTreeMap<String, String> = d
            .outputs
            .keys()
            .map(|n| Ok((d.output_path(n)?, n.clone())))
            .collect::<std::result::Result<_, ruix_common::Error>>()?;
        for entry in fs::read_dir(&scratch)? {
            let entry = entry?;
            let logical = format!("/ruix/store/{}", entry.file_name().to_string_lossy());
            if !expected.contains_key(&logical) && !mounts.contains_key(&logical) {
                return Err(Error::Build(format!("undeclared sandbox output {logical}")));
            }
        }
        let mut results = Vec::new();
        for (logical, name) in &expected {
            let path = scratch.join(logical.rsplit('/').next().unwrap());
            if !path.exists() && fs::symlink_metadata(&path).is_err() {
                return Err(Error::Build(format!(
                    "builder did not create output {logical}"
                )));
            }
            if fs::symlink_metadata(&path)?.file_type().is_symlink() {
                return Err(Error::Build(format!(
                    "top-level output cannot be a symlink: {logical}"
                )));
            }
            if let Output::Fixed { sha256 } = &d.outputs[name] {
                let actual = hash_file(&path)?;
                if &actual != sha256 {
                    return Err(Error::HashMismatch {
                        expected: sha256.clone(),
                        actual,
                    });
                }
            }
            let mut refs = BTreeSet::new();
            normalize_and_sync(&path, &scan_candidates, &mut refs)?;
            let hash = content_hash(&path)?;
            results.push((
                logical.clone(),
                name.clone(),
                path,
                hash,
                refs.into_iter().collect::<Vec<_>>(),
            ));
        }
        self.register_outputs(id, &results)?;
        report.built.push(id.into());
        Ok(())
    }
}

impl Store {
    /// How many of `d`'s outputs are registered, each checked against its
    /// recorded content hash.
    fn registered_outputs(&self, id: &str, d: &Derivation) -> Result<usize> {
        let mut existing = 0;
        for name in d.outputs.keys() {
            if let Some(meta) = self.output_metadata(id, name)? {
                let path = self.backing_path(&meta.path)?;
                verify_read_only(&path)?;
                let hash = content_hash(&path)?;
                if hash != meta.hash {
                    return Err(Error::Build(format!(
                        "registered output {} is corrupt (ruix store verify --repair)",
                        meta.path
                    )));
                }
                existing += 1;
            }
        }
        Ok(existing)
    }
    /// Move finished outputs (logical path, output name, staged path, content
    /// hash, references) into the store and register them in one metadata
    /// transaction. On any error, unregistered objects are removed; a
    /// process crash is handled by recover().
    pub(crate) fn register_outputs(
        &mut self,
        id: &str,
        results: &[(String, String, PathBuf, String, Vec<String>)],
    ) -> Result<()> {
        let publish = (|| -> Result<()> {
            for (logical, _, path, _, _) in results {
                let dest = self.backing_path(logical)?;
                if fs::symlink_metadata(&dest).is_ok() {
                    return Err(Error::Build(format!(
                        "unregistered destination already exists: {logical}"
                    )));
                }
                // Moving a directory across parents requires write access to it
                // for the `..` update. Registration occurs only after it is
                // read-only again and its metadata has been synced.
                let directory = fs::symlink_metadata(path)?.is_dir();
                if directory {
                    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
                }
                fs::rename(path, &dest)?;
                if directory {
                    fs::set_permissions(&dest, fs::Permissions::from_mode(0o555))?;
                }
                // The rename may touch a moved directory's timestamps.
                set_epoch_mtime(&dest)?;
                if directory {
                    File::open(&dest)?.sync_all()?;
                }
            }
            File::open(self.root.join("store"))?.sync_all()?;
            let tx = self.db.transaction()?;
            for (logical, name, _, hash, refs) in results {
                let refs = serde_json::to_string(refs).map_err(|e| Error::Build(e.to_string()))?;
                tx.execute(
                    "INSERT INTO outputs (derivation,name,path,hash,refs) VALUES (?1,?2,?3,?4,?5)",
                    params![id, name, logical, hash, refs],
                )?;
            }
            tx.commit()?;
            Ok(())
        })();
        if publish.is_err() {
            self.recover()?;
        }
        publish
    }
}

fn audit_output_elf(
    output: &Path,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    derivation: &Derivation,
) -> Result<()> {
    fn walk(
        path: &Path,
        files: &mut Vec<PathBuf>,
        inputs: &BTreeMap<String, PathBuf>,
    ) -> std::io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            if let Ok(target) = fs::canonicalize(path) {
                // A link to a directory (lib64 -> lib) adds nothing: the
                // directory's files are audited where they are.
                if target.is_file() {
                    files.push(target);
                }
            } else if let Ok(target) = fs::read_link(path)
                && let Some(target) = target.to_str()
                && let Some((logical, host)) = inputs
                    .iter()
                    .filter(|(logical, _)| target.starts_with(logical.as_str()))
                    .max_by_key(|(logical, _)| logical.len())
            {
                let relative = target
                    .strip_prefix(logical)
                    .unwrap_or("")
                    .trim_start_matches('/');
                let resolved = host.join(relative);
                if resolved.is_file() {
                    files.push(resolved);
                }
            }
        } else if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                walk(&entry?.path(), files, inputs)?;
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(output, &mut files, inputs)?;
    let view = tempfile::tempdir_in(
        output
            .parent()
            .ok_or_else(|| Error::Build("output has no parent".into()))?,
    )?;
    for (logical, host) in inputs {
        let dest = view.path().join(logical.trim_start_matches('/'));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(host, dest)?;
    }
    for (dest, mount) in &derivation.mounts {
        let logical = labels
            .get(&mount.input)
            .ok_or_else(|| Error::Build("missing runtime label".into()))?;
        let base = inputs
            .get(logical)
            .ok_or_else(|| Error::Build("missing runtime input".into()))?;
        let source = if mount.path == "self" {
            base.clone()
        } else {
            // Like the builder's mounts, an audit-view mount must stay inside
            // its declared input even when the input contains symlinks.
            let joined = fs::canonicalize(base.join(&mount.path))?;
            if !joined.starts_with(fs::canonicalize(base)?) {
                return Err(Error::Build(format!(
                    "runtime mount {dest} escapes input {}",
                    mount.input
                )));
            }
            joined
        };
        let target = view.path().join(dest.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(source, target)?;
    }
    // Profiles store executable and library links as logical store references.
    // Recreate those declared links under their target paths in the audit view.
    for directory in ["bin", "sbin", "lib", "libexec"] {
        let source_dir = output.join(directory);
        if !source_dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(source_dir)? {
            let entry = entry?;
            let Ok(target) = fs::read_link(entry.path()) else {
                continue;
            };
            let Some(target) = target.to_str() else {
                continue;
            };
            if let Some((logical, host)) = inputs
                .iter()
                .filter(|(logical, _)| target.starts_with(logical.as_str()))
                .max_by_key(|(logical, _)| logical.len())
            {
                let relative = target
                    .strip_prefix(logical)
                    .unwrap_or("")
                    .trim_start_matches('/');
                let resolved = host.join(relative);
                if !resolved.is_file() {
                    continue;
                }
                let dest = view.path().join(directory).join(entry.file_name());
                // A declared runtime mount at the same path (for example a
                // profile's lib/ld-musl-x86_64.so.1 that the derivation also
                // mounts for its input audit) already provides the file.
                if fs::symlink_metadata(&dest).is_ok() {
                    continue;
                }
                fs::create_dir_all(dest.parent().unwrap())?;
                std::os::unix::fs::symlink(resolved, dest)?;
            }
        }
    }
    for file in files {
        ruix_builder::audit_elf(&file, &[view.path().to_path_buf()])
            .map_err(|e| Error::Build(format!("{}: {e}", file.display())))?;
    }
    Ok(())
}

/// Remove a store object without following symlinks; read-only directories
/// are made writable first so unprivileged stores can delete 0555 trees.
pub(crate) fn remove_tree(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        for e in fs::read_dir(path)? {
            remove_tree(&e?.path())?;
        }
        fs::remove_dir(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}
// The content hash: SHA-256 of the canonical tree stream (`ruix-tree-v1`),
// which is also the substitute archive format (ruix-substitute's archive).
pub(crate) fn content_hash(path: &Path) -> Result<String> {
    ruix_substitute::archive::tree_hash(path).map_err(|e| match e {
        ruix_substitute::Error::Io(e) => Error::Io(e),
        other => Error::Build(other.to_string()),
    })
}
pub(super) fn normalize_and_sync(
    path: &Path,
    candidates: &Candidates,
    refs: &mut BTreeSet<String>,
) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    let ty = m.file_type();
    if ty.is_file() {
        let mut f = File::open(path)?;
        let keep = candidates.window();
        let mut tail = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            scan(&tail, candidates, refs)?;
            if tail.len() > keep {
                tail.drain(..tail.len() - keep);
            }
        }
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if m.permissions().mode() & 0o111 != 0 {
                0o555
            } else {
                0o444
            }),
        )?;
        set_epoch_mtime(path)?;
        f.sync_all()?;
    } else if ty.is_dir() {
        for entry in fs::read_dir(path)? {
            normalize_and_sync(&entry?.path(), candidates, refs)?;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o555))?;
        set_epoch_mtime(path)?;
        File::open(path)?.sync_all()?;
    } else if ty.is_symlink() {
        scan(
            fs::read_link(path)?.as_os_str().as_bytes(),
            candidates,
            refs,
        )?;
        set_epoch_mtime(path)?;
    } else {
        return Err(Error::Build(format!(
            "unsupported output type: {}",
            path.display()
        )));
    }
    Ok(())
}
/// Reference candidates: every known logical path, indexed by its 52-character
/// base32 hash part.
pub(crate) struct Candidates {
    paths: BTreeSet<String>,
    by_hash: BTreeMap<Vec<u8>, Vec<String>>,
    longest: usize,
}
const HASH_LEN: usize = 52;
const STORE_PREFIX: &[u8] = b"/ruix/store/";
fn is_base32(b: u8) -> bool {
    b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)
}
impl Candidates {
    pub(crate) fn new(paths: &BTreeSet<String>) -> Self {
        let mut by_hash: BTreeMap<Vec<u8>, Vec<String>> = BTreeMap::new();
        for path in paths {
            if let Some(component) = path.strip_prefix("/ruix/store/") {
                let bytes = component.as_bytes();
                if bytes.len() > HASH_LEN
                    && bytes[HASH_LEN] == b'-'
                    && bytes[..HASH_LEN].iter().all(|b| is_base32(*b))
                {
                    by_hash
                        .entry(bytes[..HASH_LEN].to_vec())
                        .or_default()
                        .push(path.clone());
                }
            }
        }
        Self {
            longest: paths.iter().map(String::len).max().unwrap_or(0),
            paths: paths.clone(),
            by_hash,
        }
    }
    /// Bytes carried between read chunks so a match spanning a boundary is seen.
    fn window(&self) -> usize {
        self.longest.max(STORE_PREFIX.len() + HASH_LEN + 1)
    }
}
fn scan(bytes: &[u8], candidates: &Candidates, refs: &mut BTreeSet<String>) -> Result<()> {
    // Absolute logical references must name a registered object.
    const WIDTH: usize = STORE_PREFIX.len() + HASH_LEN + 1;
    for window in bytes.windows(WIDTH) {
        if !window.starts_with(STORE_PREFIX)
            || window[WIDTH - 1] != b'-'
            || !window[STORE_PREFIX.len()..WIDTH - 1]
                .iter()
                .all(|b| is_base32(*b))
        {
            continue;
        }
        let matched: Vec<_> = candidates
            .paths
            .iter()
            .filter(|c| c.as_bytes().starts_with(window))
            .collect();
        if matched.is_empty() {
            return Err(Error::Build(
                "output references an unregistered store hash".into(),
            ));
        }
        for path in matched {
            refs.insert(path.clone());
        }
    }
    // Bare hash parts (as in Nix): any maximal base32 run whose last 52
    // characters are a known object's hash, followed by '-'. This finds
    // relative symlinks (`../<hash>-name`) and `$ORIGIN/../<hash>-name`
    // RUNPATHs. Only hashes of known objects are matched.
    let mut i = 0;
    while i < bytes.len() {
        if !is_base32(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_base32(bytes[i]) {
            i += 1;
        }
        if i - start >= HASH_LEN
            && i < bytes.len()
            && bytes[i] == b'-'
            && let Some(paths) = candidates.by_hash.get(&bytes[i - HASH_LEN..i])
        {
            refs.extend(paths.iter().cloned());
        }
    }
    Ok(())
}

/// Check a registered output's file types and that no file or directory in
/// it is writable. Content integrity is checked separately against the
/// recorded output hash at every call site.
pub(crate) fn verify_read_only(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    let kind = metadata.file_type();
    if kind.is_symlink() {
        return Ok(());
    }
    if !kind.is_file() && !kind.is_dir() {
        return Err(Error::Build(format!(
            "invalid registered output: {}",
            path.display()
        )));
    }
    if metadata.permissions().mode() & 0o222 != 0 {
        return Err(Error::Build(format!(
            "registered output is writable: {}",
            path.display()
        )));
    }
    if kind.is_dir() {
        for entry in fs::read_dir(path)? {
            verify_read_only(&entry?.path())?;
        }
    }
    Ok(())
}

/// Set a path's modification time to the epoch-plus-one-second used for
/// published objects, without following symlinks.
pub(crate) fn set_epoch_mtime(path: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| Error::Build(format!("path contains NUL: {}", path.display())))?;
    let times = [
        libc::timespec {
            tv_sec: 1,
            tv_nsec: 0,
        },
        libc::timespec {
            tv_sec: 1,
            tv_nsec: 0,
        },
    ];
    // SAFETY: `c` is a valid NUL-terminated path and `times` has two entries.
    let rc = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            times.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// Run an orchestrator built-in. Built-ins are part of the trusted ruix binary
/// rather than store seeds, and they create exactly the declared output.
fn run_builtin(
    d: &Derivation,
    mounts: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    scratch: &Path,
    bwrap: &Path,
    settings: &BuildSettings,
) -> Result<()> {
    match d.builder.path.as_str() {
        "unpack" => {
            let format = match d.args.first().map(String::as_str) {
                Some("tar") => ruix_source::ArchiveFormat::Tar,
                Some("tar.gz") => ruix_source::ArchiveFormat::TarGz,
                Some("tar.xz") => ruix_source::ArchiveFormat::TarXz,
                other => return Err(Error::Build(format!("unpack: bad format {other:?}"))),
            };
            let logical = labels
                .get("source")
                .ok_or_else(|| Error::Build("unpack: missing source input".into()))?;
            let archive = mounts
                .get(logical)
                .ok_or_else(|| Error::Build("unpack: source is not mounted".into()))?;
            let output = d.output_path("out")?;
            let base = output.trim_start_matches("/ruix/store/");
            match &settings.unpack_tool {
                // In the sandbox: the archive parsers see only the archive
                // and the output directory, and no network.
                Some(tool) => ruix_builder::run_tool_sandboxed(
                    bwrap,
                    tool,
                    &[
                        "unpack-source".into(),
                        "/archive".into(),
                        format!("/out/{base}").into(),
                        d.args[0].clone().into(),
                    ],
                    &[(archive.clone(), "/archive".into())],
                    (scratch, "/out"),
                )
                .map_err(|e| Error::Build(format!("unpack: {e}"))),
                None => ruix_source::unpack_archive(archive, &scratch.join(base), format)
                    .map_err(|e| Error::Build(format!("unpack: {e}"))),
            }
        }
        "graft" => {
            let path_of = |label: &str| -> Result<(&String, &PathBuf)> {
                let logical = labels
                    .get(label)
                    .ok_or_else(|| Error::Build(format!("graft: missing input {label}")))?;
                let host = mounts
                    .get(logical)
                    .ok_or_else(|| Error::Build(format!("graft: {label} is not mounted")))?;
                Ok((logical, host))
            };
            let (original, source) = path_of("original")?;
            let output_name = d.outputs.keys().next().map(String::as_str).unwrap_or("out");
            let output = d.output_path(output_name)?;
            // References to the original's own path become the graft's,
            // which needs equal lengths; a graft named otherwise works for
            // outputs that do not refer to themselves.
            let mut replacements = Vec::new();
            if original.len() == output.len() {
                replacements.push((original.clone(), output.clone()));
            } else if tree_contains(source, original.as_bytes())? {
                return Err(Error::Build(format!(
                    "graft: {original} refers to itself; name the graft with as many characters as the original"
                )));
            }
            for i in 0.. {
                let Ok((old, _)) = path_of(&format!("old-{i}")) else {
                    break;
                };
                let (new, _) = path_of(&format!("new-{i}"))?;
                replacements.push((old.clone(), new.clone()));
            }
            for (old, new) in &replacements {
                if old.len() != new.len() {
                    return Err(Error::Build(format!(
                        "graft: {old} and {new} differ in length; name the replacement (and the graft) with names of equal length"
                    )));
                }
            }
            let destination = scratch.join(output.trim_start_matches("/ruix/store/"));
            graft_tree(source, &destination, &replacements)
        }
        other => Err(Error::Build(format!("unknown builtin {other}"))),
    }
}

/// Replace every occurrence of each `(old, new)` byte string (equal
/// lengths) in `data`.
pub(crate) fn rewrite(data: &[u8], replacements: &[(String, String)]) -> Vec<u8> {
    let mut out = data.to_vec();
    for (old, new) in replacements {
        let (old, new) = (old.as_bytes(), new.as_bytes());
        let mut i = 0;
        while i + old.len() <= out.len() {
            if &out[i..i + old.len()] == old {
                out[i..i + old.len()].copy_from_slice(new);
                i += old.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Whether any file content or symlink target under `path` contains `needle`.
fn tree_contains(path: &Path, needle: &[u8]) -> Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    let found = if meta.file_type().is_symlink() {
        let target = fs::read_link(path)?;
        target
            .as_os_str()
            .as_bytes()
            .windows(needle.len())
            .any(|w| w == needle)
    } else if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            if tree_contains(&entry?.path(), needle)? {
                return Ok(true);
            }
        }
        false
    } else {
        fs::read(path)?.windows(needle.len()).any(|w| w == needle)
    };
    Ok(found)
}

/// Copy the tree `source` to `destination`, rewriting file contents and
/// symlink targets.
fn graft_tree(source: &Path, destination: &Path, replacements: &[(String, String)]) -> Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(source)?;
        let rewritten = rewrite(target.as_os_str().as_bytes(), replacements);
        std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(&rewritten), destination)?;
    } else if meta.is_dir() {
        fs::create_dir(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            graft_tree(
                &entry.path(),
                &destination.join(entry.file_name()),
                replacements,
            )?;
        }
    } else {
        fs::write(destination, rewrite(&fs::read(source)?, replacements))?;
        fs::set_permissions(destination, meta.permissions())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    /// glibc's output links lib64 to lib: a link to a directory is not a
    /// file to audit.
    #[test]
    fn the_output_audit_skips_links_to_directories() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out");
        fs::create_dir_all(output.join("lib")).unwrap();
        fs::write(output.join("lib/notes.txt"), "not ELF").unwrap();
        std::os::unix::fs::symlink("lib", output.join("lib64")).unwrap();
        let derivation = Derivation {
            network: false,
            name: "t".into(),
            system: "x86_64-unknown-linux-gnu".into(),
            builder: ruix_common::BuilderRef {
                input: "tool".into(),
                path: "bin/tool".into(),
            },
            args: Vec::new(),
            env: BTreeMap::new(),
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
            mounts: BTreeMap::new(),
            phases: Vec::new(),
        };
        audit_output_elf(&output, &BTreeMap::new(), &BTreeMap::new(), &derivation).unwrap();
    }

    #[test]
    fn grafting_rewrites_contents_and_symlink_targets() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("bin")).unwrap();
        fs::write(
            source.join("bin/tool"),
            format!("#!{DEP}/bin/sh\n{DEP}{DEP}"),
        )
        .unwrap();
        fs::set_permissions(source.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(format!("{DEP}/lib"), source.join("lib")).unwrap();
        let fixed = DEP.replace('a', "c");
        let replacements = vec![(DEP.to_string(), fixed.clone())];
        let out = dir.path().join("out");
        graft_tree(&source, &out, &replacements).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("bin/tool")).unwrap(),
            format!("#!{fixed}/bin/sh\n{fixed}{fixed}")
        );
        assert_eq!(
            fs::metadata(out.join("bin/tool")).unwrap().mode() & 0o777,
            0o755
        );
        assert_eq!(
            fs::read_link(out.join("lib")).unwrap(),
            Path::new(&format!("{fixed}/lib"))
        );
        assert!(tree_contains(&source, DEP.as_bytes()).unwrap());
        assert!(!tree_contains(&out, DEP.as_bytes()).unwrap());
    }

    const DEP: &str = "/ruix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-dep";
    const OTHER: &str = "/ruix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-other";

    fn candidates() -> Candidates {
        Candidates::new(&BTreeSet::from([DEP.to_string(), OTHER.to_string()]))
    }

    #[test]
    fn relative_symlinks_and_origin_runpaths_are_recorded_as_references() {
        let t = tempfile::tempdir().unwrap();
        let out = t.path().join("out");
        fs::create_dir_all(out.join("lib")).unwrap();
        let dep_component = DEP.trim_start_matches("/ruix/store/");
        std::os::unix::fs::symlink(
            format!("../../{dep_component}/lib/libz.so"),
            out.join("lib/libz.so"),
        )
        .unwrap();
        let other_component = OTHER.trim_start_matches("/ruix/store/");
        fs::write(
            out.join("bin"),
            format!("\x7fELF\0RUNPATH=$ORIGIN/../../{other_component}/lib\0"),
        )
        .unwrap();
        let mut refs = BTreeSet::new();
        normalize_and_sync(&out, &candidates(), &mut refs).unwrap();
        assert_eq!(refs, BTreeSet::from([DEP.to_string(), OTHER.to_string()]));
    }

    #[test]
    fn hash_like_text_without_a_known_object_is_not_a_reference() {
        let mut refs = BTreeSet::new();
        let unknown = format!("{}-thing", "c".repeat(52));
        scan(unknown.as_bytes(), &candidates(), &mut refs).unwrap();
        assert!(refs.is_empty());
        // A known hash ending a longer base32 run still matches: extra
        // references only retain more objects, which is the safe direction.
        let embedded = format!("x{}", DEP.trim_start_matches("/ruix/store/"));
        scan(embedded.as_bytes(), &candidates(), &mut refs).unwrap();
        assert_eq!(refs, BTreeSet::from([DEP.to_string()]));
        refs.clear();
        // Absolute references to unregistered hashes remain an error.
        let absolute = format!("/ruix/store/{unknown}");
        assert!(scan(absolute.as_bytes(), &candidates(), &mut refs).is_err());
    }

    #[test]
    fn references_spanning_read_chunks_are_found() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("big");
        let mut bytes = vec![b'\0'; 65536 - 20];
        bytes.extend_from_slice(b"../");
        bytes.extend_from_slice(DEP.trim_start_matches("/ruix/store/").as_bytes());
        fs::write(&file, &bytes).unwrap();
        let mut refs = BTreeSet::new();
        normalize_and_sync(&file, &candidates(), &mut refs).unwrap();
        assert_eq!(refs, BTreeSet::from([DEP.to_string()]));
    }

    #[test]
    fn profile_links_may_coincide_with_runtime_mounts_in_the_output_audit() {
        let t = tempfile::tempdir().unwrap();
        let musl = t.path().join("musl");
        fs::create_dir_all(musl.join("lib")).unwrap();
        fs::write(musl.join("lib/libc.so"), b"not an ELF file").unwrap();
        let out = t.path().join("out");
        fs::create_dir_all(out.join("lib")).unwrap();
        std::os::unix::fs::symlink(
            format!("{DEP}/lib/libc.so"),
            out.join("lib/ld-musl-x86_64.so.1"),
        )
        .unwrap();
        let inputs = BTreeMap::from([(DEP.to_string(), musl)]);
        let labels = BTreeMap::from([("musl".to_string(), DEP.to_string())]);
        let derivation: Derivation = serde_json::from_value(serde_json::json!({
            "name": "profile", "system": "x86_64-unknown-linux-gnu",
            "builder": {"input": "musl", "path": "lib/libc.so"},
            "args": [], "env": {}, "inputs": {}, "outputs": {},
            "mounts": {"/lib/ld-musl-x86_64.so.1": {"input": "musl", "path": "lib/libc.so"}}
        }))
        .unwrap();
        audit_output_elf(&out, &inputs, &labels, &derivation).unwrap();
    }

    #[test]
    fn published_trees_have_normalized_modes_and_mtimes() {
        let t = tempfile::tempdir().unwrap();
        let out = t.path().join("out");
        fs::create_dir_all(out.join("share")).unwrap();
        fs::write(out.join("share/data"), b"data").unwrap();
        fs::write(out.join("tool"), b"#!").unwrap();
        fs::set_permissions(out.join("tool"), fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink("share/data", out.join("link")).unwrap();
        normalize_and_sync(&out, &candidates(), &mut BTreeSet::new()).unwrap();
        for (path, mode) in [
            (out.clone(), Some(0o555)),
            (out.join("share"), Some(0o555)),
            (out.join("share/data"), Some(0o444)),
            (out.join("tool"), Some(0o555)),
            (out.join("link"), None),
        ] {
            let meta = fs::symlink_metadata(&path).unwrap();
            assert_eq!(meta.mtime(), 1, "{}", path.display());
            if let Some(mode) = mode {
                assert_eq!(
                    meta.permissions().mode() & 0o777,
                    mode,
                    "{}",
                    path.display()
                );
            }
        }
        verify_read_only(&out).unwrap();
        fs::set_permissions(out.join("share"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(verify_read_only(&out).is_err(), "writable nested directory");
    }
}

/// Waits before each retry round of a source download: 10s, 60s and 300s,
/// or `RUIX_FETCH_RETRY_SECONDS` (comma-separated seconds; empty for no
/// retries). Not part of any derivation.
fn fetch_retry_delays() -> Vec<std::time::Duration> {
    let spec = std::env::var("RUIX_FETCH_RETRY_SECONDS").unwrap_or_else(|_| "10,60,300".into());
    spec.split(',')
        .filter_map(|s| s.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_secs)
        .collect()
}

//! User profiles (roadmap Phase 10): `ruix install`, `remove`, `upgrade`,
//! `list-generations`, `roll-back` and `switch-generation`.
//!
//! A user's packages live in the user's own store (by default
//! `<state>/store`), so no root access is needed. A profile generation is
//! a directory of symlinks into the store (the union of its packages'
//! outputs) plus a manifest recording where each package came from, so
//! `upgrade` can evaluate it again:
//!
//! ```text
//! <state>/profiles/<profile>/<n>/        the union of generation n
//! <state>/profiles/<profile>/<n>.json    its manifest (ruix-profile-v1)
//! <state>/profiles/<profile>/current -> <n>
//! ```
//!
//! The store keeps each generation's packages through GC roots named
//! `profile-<profile>-<n>-<i>`. Programs see the packages at their
//! logical `/ruix/store` paths through `ruix shell` (see `shell.rs`).

use crate::channels;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MANIFEST_FORMAT: &str = "ruix-profile-v1";

/// One installed package: a root of a recipe module.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Package {
    /// The root derivation's name, such as `busybox-1.37.0`.
    pub name: String,
    pub output: String,
    /// Logical store path of the output.
    pub path: String,
    /// The module: relative to the channel's recipes, or an absolute path.
    pub module: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    pub format: String,
    /// The store holding the packages.
    pub store: String,
    pub packages: Vec<Package>,
}

/// `busybox-1.37.0` → `busybox`: the name without a trailing version
/// (a `-` followed by a digit and the rest).
pub fn base_name(name: &str) -> &str {
    let bytes = name.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) && i > 0 {
            return &name[..i];
        }
    }
    name
}

/// A package to build: `<module.scm>` (every root) or
/// `<module.scm>:<root>`, optionally from a channel.
#[derive(Clone, Debug)]
pub struct Spec {
    pub module: String,
    pub root: Option<String>,
    pub channel: Option<String>,
}

impl Spec {
    pub fn parse(arg: &str, channel: Option<&str>) -> Result<Self, String> {
        let (module, root) = match arg.rfind(".scm:") {
            Some(i) => (&arg[..i + 4], Some(arg[i + 5..].to_owned())),
            None => (arg, None),
        };
        if !module.ends_with(".scm") || root.as_deref() == Some("") {
            return Err(format!(
                "expected <module.scm> or <module.scm>:<root>, not {arg}"
            ));
        }
        let module = match channel {
            Some(_) => {
                let p = Path::new(module);
                if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
                    return Err(format!(
                        "{module}: a channel module must be a relative path inside the channel"
                    ));
                }
                module.to_owned()
            }
            None => fs::canonicalize(module)
                .map_err(|e| format!("{module}: {e}"))?
                .to_string_lossy()
                .into_owned(),
        };
        Ok(Self {
            module,
            root,
            channel: channel.map(str::to_owned),
        })
    }

    fn path(&self) -> Result<PathBuf, String> {
        match &self.channel {
            Some(c) => Ok(channels::channel_tree(c)?.join(&self.module)),
            None => Ok(PathBuf::from(&self.module)),
        }
    }
}

/// Evaluate and build `specs`; return the packages, in order.
pub fn build_specs(specs: &[Spec], backend: &mut Backend) -> Result<Vec<Package>, String> {
    let mut packages = Vec::new();
    for spec in specs {
        let path = spec.path()?;
        let mut plan = ruix_evaluator::evaluate_file(&path)
            .map_err(|e| format!("evaluate {}: {e}", path.display()))?;
        let names: BTreeMap<String, String> = plan
            .derivations
            .iter()
            .map(|d| Ok((d.id()?, d.name.clone())))
            .collect::<Result<_, ruix_common::Error>>()
            .map_err(|e| e.to_string())?;
        let name_of = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_owned());
        if let Some(root) = &spec.root {
            let exact: Vec<_> = plan
                .roots
                .iter()
                .filter(|r| name_of(&r.id) == *root)
                .cloned()
                .collect();
            let chosen = if exact.is_empty() {
                // After a version change: the one root with the same base name.
                let by_base: Vec<_> = plan
                    .roots
                    .iter()
                    .filter(|r| base_name(&name_of(&r.id)) == base_name(root))
                    .cloned()
                    .collect();
                let distinct: BTreeSet<_> = by_base.iter().map(|r| name_of(&r.id)).collect();
                if distinct.len() != 1 {
                    let available: Vec<_> = plan.roots.iter().map(|r| name_of(&r.id)).collect();
                    return Err(format!(
                        "{}: no root {root} (roots: {})",
                        spec.module,
                        available.join(" ")
                    ));
                }
                by_base
            } else {
                exact
            };
            plan.restrict_to_roots(chosen)
                .map_err(|e| format!("{}: {e}", spec.module))?;
        }
        let ((built, substituted, reused), grafted) = backend
            .build(&plan)
            .map_err(|e| format!("build {}: {e}", spec.module))?;
        eprintln!(
            "ruix: {}: built {built}, substituted {substituted}, reused {reused} derivation(s)",
            spec.module,
        );
        // Replacement outputs are roots only so that they are built.
        for root in plan
            .roots
            .iter()
            .filter(|r| !plan.replacements.iter().any(|p| p.new == **r))
        {
            let meta = backend
                .store()
                .output_metadata(&root.id, &root.output)
                .map_err(|e| e.to_string())?
                .ok_or("missing root output")?;
            let path = grafted.get(&meta.path).cloned().unwrap_or(meta.path);
            packages.push(Package {
                name: name_of(&root.id),
                output: root.output.clone(),
                path,
                module: spec.module.clone(),
                channel: spec.channel.clone(),
            });
        }
    }
    Ok(packages)
}

/// Make `dest` the union of the packages' output trees: real directories,
/// and a symlink to each file or symlink at its logical store path.
pub fn union(store: &ruix_store::Store, packages: &[Package], dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut owner: BTreeMap<PathBuf, String> = BTreeMap::new();
    for package in packages {
        let backing = store
            .backing_path(&package.path)
            .map_err(|e| format!("{}: {e}", package.path))?;
        let meta = fs::symlink_metadata(&backing).map_err(|e| format!("{}: {e}", package.path))?;
        if !meta.is_dir() {
            return Err(format!(
                "{} ({}) is not a directory output, so it cannot be in a profile",
                package.name, package.path
            ));
        }
        let mut pending = vec![PathBuf::new()];
        while let Some(rel) = pending.pop() {
            let mut entries: Vec<_> = fs::read_dir(backing.join(&rel))
                .map_err(|e| format!("{}: {e}", package.path))?
                .collect::<Result<_, _>>()
                .map_err(|e| format!("{}: {e}", package.path))?;
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let rel = rel.join(entry.file_name());
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                let target = dest.join(&rel);
                let clash = |other: &str| {
                    format!(
                        "profile collision at {}: {} and {other}",
                        rel.display(),
                        package.name
                    )
                };
                if kind.is_dir() {
                    match fs::symlink_metadata(&target) {
                        Ok(m) if m.is_dir() => {}
                        Ok(_) => return Err(clash(&owner[&rel])),
                        Err(_) => {
                            fs::create_dir(&target).map_err(|e| e.to_string())?;
                            owner.insert(rel.clone(), package.name.clone());
                        }
                    }
                    pending.push(rel);
                } else {
                    if fs::symlink_metadata(&target).is_ok() {
                        return Err(clash(owner.get(&rel).map_or("a directory", |s| s)));
                    }
                    let logical = format!("{}/{}", package.path, rel.display());
                    std::os::unix::fs::symlink(&logical, &target).map_err(|e| e.to_string())?;
                    owner.insert(rel, package.name.clone());
                }
            }
        }
    }
    Ok(())
}

pub fn check_profile_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(format!("invalid profile name {name:?}"))
    }
}

/// A profile's generations, locked while the value lives.
pub struct Profile {
    pub name: String,
    dir: PathBuf,
    _lock: fs::File,
}

impl Profile {
    /// Open profile `name` under `base` (see [`profiles_base`]).
    pub fn open(base: &Path, name: &str) -> Result<Self, String> {
        check_profile_name(name)?;
        let dir = base.join(name);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        Ok(Self {
            name: name.to_owned(),
            dir,
            _lock: lock,
        })
    }

    /// The path of generation `n`'s union.
    pub fn generation_path(&self, n: u64) -> PathBuf {
        self.dir.join(n.to_string())
    }

    pub fn generations(&self) -> Result<Vec<u64>, String> {
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(|e| e.to_string())? {
            let name = entry.map_err(|e| e.to_string())?.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse().ok())
            {
                out.push(n);
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn current(&self) -> Result<Option<u64>, String> {
        match fs::read_link(self.dir.join("current")) {
            Ok(t) => Ok(t.to_str().and_then(|t| t.parse().ok())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn load(&self, n: u64) -> Result<Manifest, String> {
        let path = self.dir.join(format!("{n}.json"));
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("profile {} generation {n}: {e}", self.name))?;
        let manifest: Manifest = serde_json::from_str(&text)
            .map_err(|e| format!("profile {} generation {n}: {e}", self.name))?;
        if manifest.format != MANIFEST_FORMAT {
            return Err(format!(
                "profile {} generation {n}: unknown format {}",
                self.name, manifest.format
            ));
        }
        Ok(manifest)
    }

    pub fn current_manifest(&self) -> Result<Option<Manifest>, String> {
        self.current()?.map(|n| self.load(n)).transpose()
    }

    /// Record `manifest` as a new generation (its union built from
    /// `store`, its packages rooted there) and make it current.
    pub fn add(&self, backend: &mut Backend, manifest: &Manifest) -> Result<u64, String> {
        let n = self.generations()?.last().copied().unwrap_or(0) + 1;
        let stage = self.dir.join(format!(".{n}.{}", std::process::id()));
        let _ = fs::remove_dir_all(&stage);
        union(backend.store(), &manifest.packages, &stage)?;
        for (i, package) in manifest.packages.iter().enumerate() {
            backend
                .add_root(&format!("profile-{}-{n}-{i}", self.name), &package.path)
                .map_err(|e| format!("root {}: {e}", package.path))?;
        }
        let final_dir = self.generation_path(n);
        let _ = fs::remove_dir_all(&final_dir);
        fs::rename(&stage, &final_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())? + "\n";
        let tmp = self.dir.join(format!(".{n}.json.{}", std::process::id()));
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.dir.join(format!("{n}.json"))).map_err(|e| e.to_string())?;
        self.switch(n)?;
        Ok(n)
    }

    /// Remove generation `n` (not the current one).
    pub fn delete(&self, n: u64) -> Result<(), String> {
        if self.current()? == Some(n) {
            return Err(format!("generation {n} is current"));
        }
        let dir = self.generation_path(n);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        fs::remove_file(self.dir.join(format!("{n}.json"))).map_err(|e| e.to_string())
    }

    pub fn switch(&self, n: u64) -> Result<(), String> {
        self.load(n)?;
        let tmp = self.dir.join(format!(".current.{}", std::process::id()));
        let _ = fs::remove_file(&tmp);
        std::os::unix::fs::symlink(n.to_string(), &tmp).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.dir.join("current")).map_err(|e| e.to_string())
    }
}

/// Where profile commands build and keep packages.
pub enum Backend {
    /// A store this process opens itself: `--store`, or the user's own
    /// `<state>/store` when no daemon runs.
    Local {
        store: ruix_store::Store,
        dir: String,
        bwrap: PathBuf,
        substituter: Option<ruix_store::Substituter>,
    },
    /// The system store, through `ruix daemon`; read directly.
    Daemon {
        client: crate::daemon::Client,
        store: ruix_store::Store,
        dir: String,
    },
}

impl Backend {
    /// `--store` selects a local store; otherwise the daemon when one is
    /// listening, else the user's own store.
    pub fn open(args: &Args) -> Result<Self, String> {
        if args.opts.get("--store").is_none()
            && let Some(client) = crate::daemon::Client::find()
        {
            if ["--substitute-urls", "--trusted-keys", "--substitutes"]
                .iter()
                .any(|o| args.opts.contains_key(*o))
                || args.flags.contains("--no-substitutes")
            {
                return Err(
                    "the daemon builds with root's substitutes; pass --store for a store of your own"
                        .into(),
                );
            }
            let dir = client.store_dir()?;
            let store = ruix_store::Store::open_read_only(&dir)
                .map_err(|e| format!("open store {dir}: {e}"))?;
            return Ok(Backend::Daemon { client, store, dir });
        }
        let dir = match args.opts.get("--store") {
            Some(s) => fs::create_dir_all(s)
                .and_then(|_| fs::canonicalize(s))
                .map_err(|e| format!("{s}: {e}"))?
                .to_string_lossy()
                .into_owned(),
            None => channels::state_dir()?
                .join("store")
                .to_string_lossy()
                .into_owned(),
        };
        let store = ruix_store::Store::open(&dir).map_err(|e| format!("open store {dir}: {e}"))?;
        Ok(Backend::Local {
            store,
            dir,
            bwrap: PathBuf::from(
                args.opts
                    .get("--bwrap")
                    .map(String::as_str)
                    .unwrap_or("/usr/bin/bwrap"),
            ),
            substituter: crate::substituter(&args.opts, &args.flags)?,
        })
    }

    pub fn store(&self) -> &ruix_store::Store {
        match self {
            Backend::Local { store, .. } | Backend::Daemon { store, .. } => store,
        }
    }

    /// The store's directory, as recorded in profile manifests.
    pub fn store_dir(&self) -> String {
        match self {
            Backend::Local { dir, .. } | Backend::Daemon { dir, .. } => dir.clone(),
        }
    }

    /// Build `plan`: (built, substituted, reused) derivation counts, and
    /// the grafted path of every root its replacements reach (Phase 17).
    pub fn build(
        &mut self,
        plan: &ruix_common::BuildPlan,
    ) -> Result<((usize, usize, usize), BTreeMap<String, String>), String> {
        match self {
            Backend::Local {
                store,
                bwrap,
                substituter,
                ..
            } => {
                store.set_build_settings(ruix_store::BuildSettings {
                    unpack_tool: crate::unpack_tool(bwrap),
                    ..Default::default()
                });
                let report = store
                    .build_with(plan, bwrap, substituter.as_ref())
                    .map_err(|e| e.to_string())?;
                if let Some((_, error)) = report.failed.first() {
                    return Err(format!("build: {error}"));
                }
                let mut roots = Vec::new();
                for root in plan
                    .roots
                    .iter()
                    .filter(|r| !plan.replacements.iter().any(|p| p.new == **r))
                {
                    if let Some(meta) = store
                        .output_metadata(&root.id, &root.output)
                        .map_err(|e| e.to_string())?
                    {
                        roots.push(meta.path);
                    }
                }
                let grafted = store
                    .apply_replacements(plan, &roots, bwrap)
                    .map_err(|e| format!("graft: {e}"))?;
                Ok((
                    (
                        report.built.len(),
                        report.substituted.len(),
                        report.reused.len(),
                    ),
                    grafted,
                ))
            }
            Backend::Daemon { client, .. } => {
                let response = client.request(serde_json::json!({
                    "op": "build", "plan": plan, "grafts": true,
                }))?;
                if let Some(failed) = response["failed"].as_array().filter(|f| !f.is_empty()) {
                    let errors: Vec<&str> =
                        failed.iter().filter_map(|f| f["error"].as_str()).collect();
                    return Err(format!("build: {}", errors.join("; ")));
                }
                let count = |k: &str| response[k].as_u64().unwrap_or(0) as usize;
                let grafted =
                    serde_json::from_value(response["grafted"].clone()).unwrap_or_default();
                Ok((
                    (count("built"), count("substituted"), count("reused")),
                    grafted,
                ))
            }
        }
    }

    fn add_root(&mut self, name: &str, path: &str) -> Result<(), String> {
        match self {
            Backend::Local { store, .. } => store
                .add_root(name, path)
                .map(drop)
                .map_err(|e| e.to_string()),
            Backend::Daemon { client, .. } => client
                .request(serde_json::json!({"op": "add-root", "name": name, "path": path}))
                .map(drop),
        }
    }

    fn remove_root(&mut self, name: &str) -> Result<(), String> {
        match self {
            Backend::Local { store, .. } => store.remove_root(name).map_err(|e| e.to_string()),
            Backend::Daemon { client, .. } => client
                .request(serde_json::json!({"op": "remove-root", "name": name}))
                .map(drop),
        }
    }

    /// Where this backend's profiles live.
    pub fn profiles_base(&self) -> Result<PathBuf, String> {
        match self {
            Backend::Local { .. } => Ok(channels::state_dir()?.join("profiles")),
            Backend::Daemon { client, .. } => daemon_profiles(client),
        }
    }
}

fn daemon_profiles(client: &crate::daemon::Client) -> Result<PathBuf, String> {
    let response = client.request(serde_json::json!({"op": "profile-dir"}))?;
    response["dir"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| "daemon: no profile directory".into())
}

/// Where profiles live without building anything: the daemon's per-user
/// directory when a daemon runs (and no `--store`), else `<state>/profiles`.
pub fn profiles_base(opts: &BTreeMap<String, String>) -> Result<PathBuf, String> {
    if opts.get("--store").is_none()
        && let Some(client) = crate::daemon::Client::find()
    {
        return daemon_profiles(&client);
    }
    Ok(channels::state_dir()?.join("profiles"))
}

/// Check that a profile's packages are in `backend`'s store.
fn check_store(backend: &Backend, current: Option<&Manifest>) -> Result<(), String> {
    if let Some(m) = current
        && m.store != backend.store_dir()
    {
        return Err(format!(
            "this profile's packages are in the store {}, not {}",
            m.store,
            backend.store_dir()
        ));
    }
    Ok(())
}

/// Split repeated `--channel` and the build options out of a profile
/// command's arguments.
pub struct Args {
    pub positional: Vec<String>,
    pub opts: BTreeMap<String, String>,
    pub flags: BTreeSet<String>,
}

pub fn parse(rest: &[String], extra: &[&str], flags: &[&str]) -> Result<Args, String> {
    let mut accepted: Vec<&str> = crate::BUILD_OPTIONS.to_vec();
    accepted.extend_from_slice(extra);
    let mut flag_names = vec!["--no-substitutes"];
    flag_names.extend_from_slice(flags);
    let (rest, flags) = crate::take_flags(rest, &flag_names)?;
    let (positional, opts) = crate::options(&rest, &accepted)?;
    Ok(Args {
        positional,
        opts,
        flags,
    })
}

fn print_manifest(m: &Manifest) {
    for p in &m.packages {
        let from = match &p.channel {
            Some(c) => format!("{c}:{}", p.module),
            None => p.module.clone(),
        };
        println!("  {}\t{}\t{}\t{from}", p.name, p.output, p.path);
    }
}

fn record(profile: &Profile, backend: &mut Backend, manifest: Manifest) -> Result<(), String> {
    let n = profile.add(backend, &manifest)?;
    println!("profile {} generation {n}", profile.name);
    print_manifest(&manifest);
    Ok(())
}

fn profile_name(opts: &BTreeMap<String, String>) -> &str {
    opts.get("--profile")
        .map(String::as_str)
        .unwrap_or("default")
}

pub fn install(rest: &[String]) -> Result<(), String> {
    let args = parse(rest, &["--profile", "--channel"], &[])?;
    if args.positional.is_empty() {
        return Err(crate::usage().into());
    }
    let channel = args.opts.get("--channel").map(String::as_str);
    let specs = args
        .positional
        .iter()
        .map(|a| Spec::parse(a, channel))
        .collect::<Result<Vec<_>, _>>()?;
    let mut backend = Backend::open(&args)?;
    let profile = Profile::open(&backend.profiles_base()?, profile_name(&args.opts))?;
    let current = profile.current_manifest()?;
    check_store(&backend, current.as_ref())?;
    let new = build_specs(&specs, &mut backend)?;
    let names: BTreeSet<_> = new.iter().map(|p| p.name.clone()).collect();
    let bases: BTreeSet<_> = new.iter().map(|p| base_name(&p.name).to_owned()).collect();
    let mut packages: Vec<Package> = current
        .as_ref()
        .map(|m| m.packages.clone())
        .unwrap_or_default()
        .into_iter()
        // Installing a package replaces the same package (any version).
        .filter(|p| !names.contains(&p.name) && !bases.contains(base_name(&p.name)))
        .collect();
    packages.extend(new);
    let manifest = Manifest {
        format: MANIFEST_FORMAT.into(),
        store: backend.store_dir(),
        packages,
    };
    if current.as_ref() == Some(&manifest) {
        println!("nothing to install: the profile already has these packages");
        return Ok(());
    }
    record(&profile, &mut backend, manifest)
}

fn matches(package: &Package, name: &str) -> bool {
    package.name == name || base_name(&package.name) == name
}

pub fn remove(rest: &[String]) -> Result<(), String> {
    let args = parse(rest, &["--profile"], &[])?;
    if args.positional.is_empty() {
        return Err(crate::usage().into());
    }
    let mut backend = Backend::open(&args)?;
    let profile = Profile::open(&backend.profiles_base()?, profile_name(&args.opts))?;
    let current = profile
        .current_manifest()?
        .ok_or_else(|| format!("profile {} has no generation yet", profile.name))?;
    for name in &args.positional {
        if !current.packages.iter().any(|p| matches(p, name)) {
            return Err(format!("profile {} has no package {name}", profile.name));
        }
    }
    check_store(&backend, Some(&current))?;
    let manifest = Manifest {
        packages: current
            .packages
            .iter()
            .filter(|p| !args.positional.iter().any(|n| matches(p, n)))
            .cloned()
            .collect(),
        ..current
    };
    record(&profile, &mut backend, manifest)
}

pub fn upgrade(rest: &[String]) -> Result<(), String> {
    let args = parse(rest, &["--profile"], &[])?;
    let mut backend = Backend::open(&args)?;
    let profile = Profile::open(&backend.profiles_base()?, profile_name(&args.opts))?;
    let current = profile
        .current_manifest()?
        .ok_or_else(|| format!("profile {} has no generation yet", profile.name))?;
    for name in &args.positional {
        if !current.packages.iter().any(|p| matches(p, name)) {
            return Err(format!("profile {} has no package {name}", profile.name));
        }
    }
    check_store(&backend, Some(&current))?;
    let mut packages = Vec::new();
    for package in &current.packages {
        if !args.positional.is_empty() && !args.positional.iter().any(|n| matches(package, n)) {
            packages.push(package.clone());
            continue;
        }
        let spec = Spec {
            module: package.module.clone(),
            root: Some(package.name.clone()),
            channel: package.channel.clone(),
        };
        let mut built = build_specs(std::slice::from_ref(&spec), &mut backend)?;
        built.retain(|p| p.output == package.output);
        let new = built
            .pop()
            .ok_or_else(|| format!("{}: no output {}", package.name, package.output))?;
        if new.path != package.path {
            eprintln!(
                "ruix: upgrade {} -> {} ({})",
                package.name, new.name, new.path
            );
        }
        packages.push(new);
    }
    let manifest = Manifest {
        packages,
        ..current.clone()
    };
    if manifest == current {
        println!("nothing to upgrade");
        return Ok(());
    }
    record(&profile, &mut backend, manifest)
}

pub fn list_generations(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--profile", "--store"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let profile = Profile::open(&profiles_base(&opts)?, profile_name(&opts))?;
    let current = profile.current()?;
    for n in profile.generations()? {
        let marker = if Some(n) == current { " (current)" } else { "" };
        println!("generation {n}{marker}");
        print_manifest(&profile.load(n)?);
    }
    Ok(())
}

pub fn roll_back(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--profile", "--store"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let profile = Profile::open(&profiles_base(&opts)?, profile_name(&opts))?;
    let current = profile
        .current()?
        .ok_or_else(|| format!("profile {} has no generation yet", profile.name))?;
    let earlier = profile
        .generations()?
        .into_iter()
        .rfind(|n| *n < current)
        .ok_or_else(|| format!("generation {current} is the oldest generation"))?;
    profile.switch(earlier)?;
    println!("switched from generation {current} to {earlier}");
    Ok(())
}

pub fn switch_generation(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--profile", "--store"])?;
    let [n] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    let n: u64 = n.parse().map_err(|_| format!("invalid generation {n}"))?;
    let profile = Profile::open(&profiles_base(&opts)?, profile_name(&opts))?;
    let current = profile.current()?;
    profile.switch(n)?;
    println!("switched from generation {} to {n}", current.unwrap_or(0));
    Ok(())
}

/// `ruix delete-generations [<n>...] [--profile NAME]`: delete the named
/// generations, or every generation but the current one, and their GC
/// roots, so `ruix gc` can collect what only they kept.
pub fn delete_generations(rest: &[String]) -> Result<(), String> {
    let args = parse(rest, &["--profile"], &[])?;
    let mut backend = Backend::open(&args)?;
    let profile = Profile::open(&backend.profiles_base()?, profile_name(&args.opts))?;
    let current = profile.current()?;
    let all = profile.generations()?;
    let doomed: Vec<u64> = if args.positional.is_empty() {
        all.iter()
            .copied()
            .filter(|n| Some(*n) != current)
            .collect()
    } else {
        args.positional
            .iter()
            .map(|n| {
                let n: u64 = n.parse().map_err(|_| format!("invalid generation {n}"))?;
                if Some(n) == current {
                    return Err(format!("generation {n} is current; switch first"));
                }
                if !all.contains(&n) {
                    return Err(format!("profile {} has no generation {n}", profile.name));
                }
                Ok(n)
            })
            .collect::<Result<_, String>>()?
    };
    for n in doomed {
        let manifest = profile.load(n)?;
        for i in 0..manifest.packages.len() {
            let root = format!("profile-{}-{n}-{i}", profile.name);
            if let Err(e) = backend.remove_root(&root) {
                eprintln!("ruix: root {root}: {e}");
            }
        }
        profile.delete(n)?;
        println!("deleted generation {n}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_names_drop_the_version() {
        assert_eq!(base_name("busybox-1.37.0"), "busybox");
        assert_eq!(base_name("openssh-9.9p2"), "openssh");
        assert_eq!(base_name("core-profile"), "core-profile");
        assert_eq!(base_name("linux-headers-6.12.73"), "linux-headers");
        assert_eq!(base_name("x86_64-tools"), "x86_64-tools");
    }

    #[test]
    fn specs_name_a_module_and_optionally_a_root() {
        let s = Spec::parse("scheme/chains/a.scm:busybox-1.37.0", Some("ruix")).unwrap();
        assert_eq!(s.module, "scheme/chains/a.scm");
        assert_eq!(s.root.as_deref(), Some("busybox-1.37.0"));
        assert!(Spec::parse("../a.scm", Some("ruix")).is_err());
        assert!(Spec::parse("/a.scm", Some("ruix")).is_err());
        assert!(Spec::parse("a.scm:", Some("ruix")).is_err());
        assert!(Spec::parse("a.txt", Some("ruix")).is_err());
    }
}

mod channels;
mod cve;
mod daemon;
mod image;
mod import;
mod lint;
mod pack;
mod profile;
mod refresh;
mod shell;
mod system;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

/// One seed reached from a build plan's roots.
struct ClosureSeed {
    name: String,
    sha256: String,
    form: &'static str,
    used_by: std::collections::BTreeSet<String>,
}

/// Walk the plan from its roots and collect every seed input, keyed by logical
/// store path. Derivation inputs absent from the plan (raw-ID references) are
/// returned separately: their seeds cannot be seen from this module.
/// Seeds by store path, derivations walked, and external `(id, output)` inputs.
type SeedClosure = (
    std::collections::BTreeMap<String, ClosureSeed>,
    usize,
    std::collections::BTreeSet<(String, String)>,
);

fn plan_seed_closure(plan: &ruix_common::BuildPlan) -> Result<SeedClosure, String> {
    use ruix_common::Input;
    let mut by_id = std::collections::BTreeMap::new();
    for d in &plan.derivations {
        by_id.insert(d.id().map_err(|e| format!("seeds: {e}"))?, d);
    }
    let mut seeds = std::collections::BTreeMap::<String, ClosureSeed>::new();
    let mut external = std::collections::BTreeSet::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut pending: Vec<String> = plan.roots.iter().map(|r| r.id.clone()).collect();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(d) = by_id.get(&id) else {
            continue;
        };
        for input in d.inputs.values() {
            match input {
                Input::Seed { sha256, name } | Input::SeedTree { sha256, name } => {
                    let path = input.seed_path().map_err(|e| format!("seeds: {e}"))?;
                    let form = if matches!(input, Input::SeedTree { .. }) {
                        "tree"
                    } else {
                        "file"
                    };
                    seeds
                        .entry(path)
                        .or_insert_with(|| ClosureSeed {
                            name: name.clone(),
                            sha256: sha256.clone(),
                            form,
                            used_by: Default::default(),
                        })
                        .used_by
                        .insert(d.name.clone());
                }
                Input::Derivation { id, output } => {
                    if by_id.contains_key(id) {
                        pending.push(id.clone());
                    } else {
                        external.insert((id.clone(), output.clone()));
                    }
                }
            }
        }
    }
    let walked = seen.iter().filter(|id| by_id.contains_key(*id)).count();
    Ok((seeds, walked, external))
}

fn provenance_counts(
    kinds: impl Iterator<Item = ruix_store::Provenance>,
) -> std::collections::BTreeMap<&'static str, usize> {
    let mut counts: std::collections::BTreeMap<_, _> = ruix_store::Provenance::ALL
        .iter()
        .map(|p| (p.as_str(), 0))
        .collect();
    for kind in kinds {
        *counts.get_mut(kind.as_str()).unwrap() += 1;
    }
    counts
}

fn origins_json(origins: &[ruix_store::SeedOrigin]) -> serde_json::Value {
    origins
        .iter()
        .map(|o| {
            serde_json::json!({
                "kind": o.kind.as_str(),
                "location": o.location,
                "content": o.content.as_str(),
            })
        })
        .collect()
}

fn origins_text(origins: &[ruix_store::SeedOrigin]) -> String {
    if origins.is_empty() {
        "-".into()
    } else {
        origins
            .iter()
            .map(|o| o.location.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn counts_text(counts: &std::collections::BTreeMap<&'static str, usize>) -> String {
    ruix_store::Provenance::ALL
        .iter()
        .map(|p| format!("{}={}", p.as_str(), counts[p.as_str()]))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text rows: `<marker> <provenance> <name> <path> <sha256> <origins>`; the
/// marker `!` flags host-provided bytes (Phase 7 R1 trust-reduction targets).
fn seed_row(
    provenance: ruix_store::Provenance,
    name: &str,
    path: &str,
    sha256: &str,
    origins: &[ruix_store::SeedOrigin],
) -> String {
    format!(
        "{}\t{}\t{name}\t{path}\t{sha256}\t{}",
        if provenance.is_host_provided() {
            "!"
        } else {
            " "
        },
        provenance.as_str(),
        origins_text(origins)
    )
}

fn seeds_command(rest: &[String]) -> Result<(), String> {
    let mut json = false;
    let mut inventory = false;
    let mut remaining = Vec::new();
    for arg in rest {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--inventory" if !inventory => inventory = true,
            "--json" | "--inventory" => return Err(format!("duplicate option {arg}")),
            _ => remaining.push(arg.clone()),
        }
    }
    let (pos, opts) = options(&remaining, &["--store"])?;
    let store_path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let emit = |value: serde_json::Value| -> Result<(), String> {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| format!("seeds: {e}"))?
        );
        Ok(())
    };
    if inventory {
        if !pos.is_empty() {
            return Err(usage().into());
        }
        let store = ruix_store::Store::open_read_only(store_path)
            .map_err(|e| format!("seeds: open store {store_path}: {e}"))?;
        let records = store.seed_records().map_err(|e| format!("seeds: {e}"))?;
        let counts = provenance_counts(records.iter().map(|r| r.provenance()));
        if json {
            let seeds: Vec<_> = records
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "name": r.name,
                        "path": r.path,
                        "sha256": r.sha256,
                        "provenance": r.provenance().as_str(),
                        "host_provided": r.provenance().is_host_provided(),
                        "content": r.content().as_str(),
                        "fetched_source": r.is_fetched_source(),
                        "origins": origins_json(&r.origins),
                    })
                })
                .collect();
            return emit(serde_json::json!({
                "format": "ruix-seed-inventory-v1",
                "seeds": seeds,
                "counts": counts,
            }));
        }
        println!("seed inventory: {} registered seed(s)", records.len());
        for r in &records {
            println!(
                "{}",
                seed_row(r.provenance(), &r.name, &r.path, &r.sha256, &r.origins)
            );
        }
        println!("counts: {}", counts_text(&counts));
        return Ok(());
    }
    if pos.len() != 1 {
        return Err(usage().into());
    }
    let plan = ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| format!("{e}"))?;
    let (closure, derivation_count, external) = plan_seed_closure(&plan)?;
    // A read-only query does not create a store; with none, nothing is registered.
    let store = if Path::new(store_path).join(".ruix-store-v1").exists() {
        Some(
            ruix_store::Store::open_read_only(store_path)
                .map_err(|e| format!("seeds: open store {store_path}: {e}"))?,
        )
    } else {
        eprintln!("ruix: no store at {store_path}; seeds are reported unregistered");
        None
    };
    let mut rows = Vec::new();
    for (path, seed) in &closure {
        let record = match &store {
            Some(store) => store.seed_record(path).map_err(|e| format!("seeds: {e}"))?,
            None => None,
        };
        let (provenance, origins) = match record {
            Some(r) if r.sha256 == seed.sha256 && r.name == seed.name => {
                (r.provenance(), r.origins)
            }
            _ => (ruix_store::Provenance::Unregistered, Vec::new()),
        };
        rows.push((path, seed, provenance, origins));
    }
    let counts = provenance_counts(rows.iter().map(|r| r.2));
    let by_id: std::collections::BTreeMap<_, _> = plan
        .derivations
        .iter()
        .map(|d| (d.id().unwrap_or_default(), d.name.clone()))
        .collect();
    let roots: Vec<_> = plan
        .roots
        .iter()
        .map(|r| {
            let name = by_id
                .get(&r.id)
                .cloned()
                .unwrap_or_else(|| "external".into());
            (name, r.id.clone(), r.output.clone())
        })
        .collect();
    if json {
        let seeds: Vec<_> = rows
            .iter()
            .map(|(path, seed, provenance, origins)| {
                serde_json::json!({
                    "name": seed.name,
                    "path": path,
                    "sha256": seed.sha256,
                    "form": seed.form,
                    "provenance": provenance.as_str(),
                    "host_provided": provenance.is_host_provided(),
                    "origins": origins_json(origins),
                    "used_by": seed.used_by,
                })
            })
            .collect();
        return emit(serde_json::json!({
            "format": "ruix-seeds-v1",
            "derivations": roots.iter().map(|r| r.0.clone()).collect::<Vec<_>>(),
            "roots": roots
                .iter()
                .map(|(name, id, output)| serde_json::json!({"name": name, "id": id, "output": output}))
                .collect::<Vec<_>>(),
            "closure_derivations": derivation_count,
            "seeds": seeds,
            "counts": counts,
            "external_inputs": external
                .iter()
                .map(|(id, output)| serde_json::json!({"id": id, "output": output}))
                .collect::<Vec<_>>(),
        }));
    }
    let names: Vec<_> = roots.iter().map(|r| r.0.as_str()).collect();
    println!(
        "seed closure of {}: {} derivation(s), {} seed(s)",
        names.join(" "),
        derivation_count,
        rows.len()
    );
    for (path, seed, provenance, origins) in &rows {
        println!(
            "{}",
            seed_row(*provenance, &seed.name, path, &seed.sha256, origins)
        );
    }
    println!("counts: {}", counts_text(&counts));
    for (id, output) in &external {
        println!("external input (seeds not visible): {id} {output}");
    }
    Ok(())
}

fn open_store(
    opts: &std::collections::BTreeMap<String, String>,
) -> Result<ruix_store::Store, String> {
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    ruix_store::Store::open(path).map_err(|e| format!("open store {path}: {e}"))
}

fn usage() -> &'static str {
    concat!(
        "usage: ruix build <module.scm> [--store <directory>] [--bwrap <absolute-path>]\n",
        "                  [--substitute-urls \"<url> ...\" --trusted-keys <file>\n",
        "                   | --substitutes <file> | --no-substitutes]\n",
        "                  [--max-silent-time <seconds>] [--timeout <seconds>] [--keep-failed] [--keep-going]\n",
        "                  [--source-mirrors \"<template> ...\"] [--no-grafts] [--check]\n",
        "       ruix challenge <store-path | module.scm>... [--store <directory>]\n",
        "                  [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file>]\n",
        "       ruix log <store-path | derivation-id> [--store <directory>]\n",
        "       ruix processes\n",
        "       ruix pull [--channels <file>] [--commit <channel>=<commit>]... [--allow-downgrades]\n",
        "       ruix pull --list-generations | --rollback | --switch-generation <n>\n",
        "       ruix describe [--format text|lock] [--generation <n>]\n",
        "       ruix time-machine [--channels <file>] [--commit <channel>=<commit>]... -- <command>...\n",
        "       ruix install <package>... [--channel <name>] [--profile <name>] [--store <directory>]\n",
        "       ruix upgrade [<name>...] [--profile <name>]\n",
        "       ruix remove <name>... [--profile <name>]\n",
        "       ruix list-generations | roll-back | switch-generation <n> [--profile <name>]\n",
        "       ruix delete-generations [<n>...] [--profile <name>]\n",
        "       ruix shell [<package>...] [--channel <name>] [--profile <name>] [--container [--network]]\n",
        "                  [-- <command>...]\n",
        "       ruix pack [<package>...] [--channel <name>] [--profile <name>] --output <file>\n",
        "                  [--format tarball|oci] [--symlink <path>=<profile path>]...\n",
        "                  [--entry-point <profile path>] [--tag <name:tag>]\n",
        "       (a <package> is <module.scm> or <module.scm>:<root>; install, upgrade, shell\n",
        "        and pack also take the build and substitute options)\n",
        "       (eval, build, seeds, system build, check-recipes and check-repo take\n",
        "        --channel <name> to read recipes from a pulled channel)\n",
        "       ruix publish <store-path>... --secret-key <file> --to <directory>\n",
        "                  [--part-size <bytes>] [--store <directory>]\n",
        "       ruix substitute-key generate <name> --secret-out <file>\n",
        "       ruix substitute-key resign --legacy-key <file> --secret-key <file> <info-file>...\n",
        "       ruix eval <module.scm>\n",
        "       ruix check-repo [--scheme <directory>]\n",
        "       ruix check-recipes [--scheme <directory>]\n",
        "       ruix import-seed <file> <sha256> <name> [--kind source|binary] [--store <directory>]\n",
        "       ruix fetch-source <url> <sha256> <name> [--kind source|binary] [--store <directory>]\n",
        "       ruix unpack-source <archive> <destination> <tar|tar.gz|tar.xz>\n",
        "       ruix closure <store-path>... [--store <directory>]\n",
        "       ruix seeds [--json] <module.scm> [--store <directory>]\n",
        "       ruix seeds --inventory [--json] [--store <directory>]\n",
        "       ruix gc [--dry-run] [--allow-no-roots] [--store <directory>]\n",
        "       ruix root <add <name> <store-path>|remove <name>|list> [--store <directory>]\n",
        "       ruix system build <os.scm> [--dry-run] [--store <directory>] [build options]\n",
        "       ruix system import <manifest.json> --roots <json-file> [--store <directory>]\n",
        "       ruix image <generation>... --kernel <file> --busybox <file> --init <file> --output <disk.img>\n",
        "                  [--store <directory>] [--size-mib <n>] [--ssh-shim <store-path>]\n",
        "                  [--tools <directory>] [--ruix <static ruix>]\n",
        "       ruix image select <disk.img> <generation> [--tools <directory> [--store <directory>]]\n",
        "       ruix system switch <generation> [--store <directory>] [--root <directory>]\n",
        "                  [--socket <path>] [--no-bootloader] [--no-reload] [--allow-downgrades]\n",
        "       ruix system describe <generation> [--cve] [--store <directory>]\n",
        "       ruix system list-generations [--store <directory>]\n",
        "       ruix system roll-back [--store <directory>] [--no-bootloader] [--no-reload]\n",
        "       ruix system delete-generations [<number>|<id>...] [--store <directory>] [--no-bootloader]\n",
        "       ruix system manifest [<generation>] [--store <directory>]\n",
        "       ruix system install [<generation> <device>] [--store <directory>] [--size-mib <n>] [--yes]\n",
        "       ruix system receive [--switch] [--store <directory>] [--authorized-keys <file>]\n",
        "                  [--substitutes <file>] (a deployment on stdin)\n",
        "       ruix store missing [--store <directory>] [--substitutes <file>] (paths on stdin)\n",
        "       ruix store verify [--repair] [--store <directory>] [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file>]\n",
        "       ruix lint <module.scm>... [--cargo-lock <file>] [--network] [--cve [--baseline <file>]]\n",
        "       ruix refresh <module.scm>...\n",
        "       ruix import crates <Cargo.lock> --name <list> [--origin <text>]\n",
        "       ruix daemon [--store <directory>] [--socket <path>] [--substitutes <file>] [--bwrap <path>]\n",
        "       ruix deploy <generation> --target <user@host> --secret-key <file> [--port <n>]\n",
        "                  [--identity <file>] [--ssh-option <option>]... [--store <directory>]\n",
        "                  [--remote-ruix <path>] [--secrets <directory>] [--no-switch]\n",
        "                  [--allow-downgrades]\n",
        "       ruix secrets install [--root <directory>] (from ruix deploy, on stdin)\n",
        "       ruix ctl [--socket <path>] <status|start <name>|stop <name>|restart <name>\n",
        "                  |action <name> <action>|poweroff|reboot|halt|suspend>"
    )
}
/// Remove boolean flags from `args`, rejecting duplicates.
fn take_flags(
    args: &[String],
    names: &[&str],
) -> Result<(Vec<String>, std::collections::BTreeSet<String>), String> {
    let mut rest = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for arg in args {
        if names.contains(&arg.as_str()) {
            if !seen.insert(arg.clone()) {
                return Err(format!("duplicate option {arg}"));
            }
        } else {
            rest.push(arg.clone());
        }
    }
    Ok((rest, seen))
}
fn seed_content(
    opts: &std::collections::BTreeMap<String, String>,
) -> Result<ruix_store::SeedContent, String> {
    match opts.get("--kind") {
        None => Ok(ruix_store::SeedContent::Unknown),
        Some(kind) => ruix_store::SeedContent::parse(kind)
            .ok_or_else(|| format!("--kind must be source, binary, or unknown, not {kind}")),
    }
}
fn options(
    args: &[String],
    accepted: &[&str],
) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let mut positional = Vec::new();
    let mut flags = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let x = &args[i];
        if x.starts_with("--") {
            if !accepted.contains(&x.as_str()) {
                return Err(format!("unknown option {x}"));
            }
            i += 1;
            let value = args
                .get(i)
                .ok_or_else(|| format!("missing value for {x}"))?;
            if flags.insert(x.clone(), value.clone()).is_some() {
                return Err(format!("duplicate option {x}"));
            }
        } else {
            positional.push(x.clone());
        }
        i += 1;
    }
    Ok((positional, flags))
}
fn scheme_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("read module directory: {e}"))?;
        let ty = entry
            .file_type()
            .map_err(|e| format!("inspect module entry: {e}"))?;
        if ty.is_symlink() {
            return Err(format!(
                "module tree contains symlink: {}",
                entry.path().display()
            ));
        }
        if ty.is_dir() {
            scheme_files(&entry.path(), files)?;
        } else if ty.is_file() && entry.path().extension().is_some_and(|s| s == "scm") {
            files.push(entry.path());
        }
    }
    Ok(())
}
static USED_CHANNELS: std::sync::Mutex<std::collections::BTreeMap<String, PathBuf>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The commit checked out in a channel's directory (`-dirty` with
/// uncommitted changes), if it is a Git work tree.
fn channel_commit(dir: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let commit = git(&["rev-parse", "HEAD"])?;
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    Some(if dirty {
        format!("{commit}-dirty")
    } else {
        commit
    })
}

fn run() -> Result<(), String> {
    // `channel:<name>/...` imports read that channel's recipes; the
    // channels used are recorded (`ruix system build` notes their commits).
    ruix_evaluator::set_channel_resolver(|name| {
        let dir = channels::channel_tree(name)?;
        USED_CHANNELS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_owned(), dir.clone());
        Ok(dir)
    });
    run_args(env::args().skip(1).collect())
}

/// Run one command (also the command of a time-machine run).
fn run_args(args: Vec<String>) -> Result<(), String> {
    let args = channels::resolve_channel_args(args)?;
    let (cmd, rest) = args.split_first().ok_or_else(|| usage().to_owned())?;
    match cmd.as_str() {
        "pull" => channels::pull(rest)?,
        "describe" => channels::describe(rest)?,
        "time-machine" => channels::time_machine(rest)?,
        "install" => profile::install(rest)?,
        "remove" => profile::remove(rest)?,
        "upgrade" => profile::upgrade(rest)?,
        "list-generations" => profile::list_generations(rest)?,
        "roll-back" => profile::roll_back(rest)?,
        "switch-generation" => profile::switch_generation(rest)?,
        "delete-generations" => profile::delete_generations(rest)?,
        "shell" => shell::shell(rest)?,
        "pack" => pack::pack(rest)?,
        "image" => {
            if rest.first().is_some_and(|arg| arg == "select") {
                let (pos, opts) = options(&rest[1..], &["--tools", "--store"])?;
                if pos.len() != 2 {
                    return Err(
                        "usage: ruix image select <disk.img> <generation-label> [--tools <dir>]"
                            .into(),
                    );
                }
                // Kept alive for the call: its scratch bin/ holds mcopy.
                let tools = match opts.get("--tools") {
                    Some(dir) => {
                        let store = opts
                            .get("--store")
                            .map(|path| {
                                ruix_store::Store::open_read_only(path)
                                    .map_err(|e| format!("open store {path}: {e}"))
                            })
                            .transpose()?;
                        Some(image::ImageTools::from_dir(Path::new(dir), store.as_ref())?)
                    }
                    None => None,
                };
                let mcopy = match &tools {
                    Some(tools) => tools.mcopy.clone(),
                    None => image::find_tool("mcopy")
                        .ok_or("ruix image select needs mcopy (mtools) on PATH, or --tools")?,
                };
                image::select(Path::new(&pos[0]), &pos[1], &mcopy)?;
                println!("next boot generation: {}", pos[1]);
                return Ok(());
            }
            let (pos, opts) = options(
                rest,
                &[
                    "--store",
                    "--kernel",
                    "--busybox",
                    "--init",
                    "--ruix",
                    "--ssh-shim",
                    "--output",
                    "--tools",
                    "--size-mib",
                ],
            )?;
            if pos.is_empty() {
                return Err(usage().into());
            }
            let required = |key: &str| {
                opts.get(key)
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("image requires {key}"))
            };
            let size_mib = opts
                .get("--size-mib")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|e| format!("invalid --size-mib: {e}"))?
                .unwrap_or(2048);
            image::root_sectors(size_mib)?;
            let output = required("--output")?;
            let store = open_store(&opts)?;
            // Defaults from the default generation's provenance (kernel,
            // initrd-busybox, image-tools, ssh-shim), and on a ruix machine
            // its own /sbin/steelman.
            let default = image::load_generation(&store, &pos[0])?;
            let provenance = |key: &str| default.manifest.provenance.get(key).cloned();
            let from_store = |option: &str, key: &str| -> Result<PathBuf, String> {
                match (opts.get(option), provenance(key)) {
                    (Some(path), _) => Ok(PathBuf::from(path)),
                    (None, Some(logical)) => image::resolve_store_file(&store, &logical),
                    (None, None) => Err(format!("image requires {option} (or provenance.{key})")),
                }
            };
            let kernel = from_store("--kernel", "kernel")?;
            let busybox = from_store("--busybox", "initrd-busybox")?;
            let init = match opts.get("--init") {
                Some(init) => PathBuf::from(init),
                None if Path::new("/sbin/steelman").is_file() => PathBuf::from("/sbin/steelman"),
                None => return Err("image requires --init".into()),
            };
            let tools_dir = opts
                .get("--tools")
                .cloned()
                .or_else(|| provenance("image-tools"));
            let ssh_shim = opts
                .get("--ssh-shim")
                .cloned()
                .or_else(|| provenance("ssh-shim"));
            let tools = match &tools_dir {
                Some(dir) => image::ImageTools::from_dir(Path::new(dir), Some(&store))?,
                None => image::ImageTools::discover()?,
            };
            image::assemble_image(
                &store,
                &tools,
                &image::ImageRequest {
                    generation_ids: &pos,
                    kernel: &kernel,
                    busybox: &busybox,
                    init: &init,
                    ruix: opts.get("--ruix").map(Path::new),
                    ssh_shim: ssh_shim.as_deref(),
                    output: &output,
                    size_mib,
                },
            )?;
        }
        "system" if rest.first().is_some_and(|arg| arg == "switch") => system::switch(&rest[1..])?,
        "system" if rest.first().is_some_and(|arg| arg == "list-generations") => {
            system::list_generations(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "roll-back") => {
            system::roll_back(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "delete-generations") => {
            system::delete_generations(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "manifest") => {
            system::manifest(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "describe") => {
            system::describe(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "install") => {
            system::install(&rest[1..])?
        }
        "system" if rest.first().is_some_and(|arg| arg == "receive") => {
            system::receive(&rest[1..])?
        }
        "store" if rest.first().is_some_and(|arg| arg == "missing") => system::missing(&rest[1..])?,
        "store" if rest.first().is_some_and(|arg| arg == "verify") => store_verify(&rest[1..])?,
        "deploy" => system::deploy(rest)?,
        "challenge" => challenge(rest)?,
        "secrets" if rest.first().is_some_and(|arg| arg == "install") => {
            system::secrets_install(&rest[1..])?
        }
        "daemon" => daemon::daemon(rest)?,
        "processes" => daemon::processes(rest)?,
        "import" => import::import(rest)?,
        "lint" => lint::lint(rest)?,
        "refresh" => refresh::refresh(rest)?,
        "system" if rest.first().is_some_and(|arg| arg == "import") => {
            let (pos, opts) = options(&rest[1..], &["--store", "--roots"])?;
            if pos.len() != 1 {
                return Err(
                    "usage: ruix system import <manifest.json> --roots <roots.json> [--store DIR]"
                        .into(),
                );
            }
            let roots_path = opts
                .get("--roots")
                .ok_or("system import requires --roots")?;
            let manifest: ruix_common::SystemManifest = serde_json::from_slice(
                &fs::read(&pos[0]).map_err(|e| format!("read manifest: {e}"))?,
            )
            .map_err(|e| format!("decode manifest JSON: {e}"))?;
            let roots: std::collections::BTreeMap<String, String> = serde_json::from_slice(
                &fs::read(roots_path).map_err(|e| format!("read package roots: {e}"))?,
            )
            .map_err(|e| format!("decode package roots JSON: {e}"))?;
            let (id, _) = create_generation(
                opts.get("--store").map(String::as_str).unwrap_or(".ruix"),
                &manifest,
                Some(&roots),
            )
            .map_err(|e| format!("import generation: {e}"))?;
            println!("{id}");
        }
        "gc" => {
            let (rest, flags) = take_flags(rest, &["--dry-run", "--allow-no-roots"])?;
            let (pos, opts) = options(&rest, &["--store"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let dry_run = flags.contains("--dry-run");
            let collected = if let Some(client) = store_daemon(path) {
                let response = client.request(serde_json::json!({
                    "op": "gc",
                    "dry_run": dry_run,
                    "allow_no_roots": flags.contains("--allow-no-roots"),
                }))?;
                serde_json::from_value(response["collected"].clone())
                    .map_err(|e| format!("daemon gc: {e}"))?
            } else if dry_run {
                let store = ruix_store::Store::open_read_only(path)
                    .map_err(|e| format!("open store {path}: {e}"))?;
                store.gc_plan().map_err(|e| format!("gc: {e}"))?
            } else {
                let mut store = open_store(&opts)?;
                store
                    .gc_with(ruix_store::GcOptions {
                        dry_run: false,
                        allow_no_roots: flags.contains("--allow-no-roots"),
                    })
                    .map_err(|e| format!("gc: {e}"))?
            };
            let verb = if dry_run {
                "would collect"
            } else {
                "collected"
            };
            for object in collected {
                println!("{verb} {object}");
            }
        }
        "root" => {
            let (pos, opts) = options(rest, &["--store"])?;
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            match pos
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["add", name, object] => {
                    if let Some(client) = store_daemon(path) {
                        let r = client.request(serde_json::json!({
                            "op": "system-root", "action": "add", "name": name, "path": object,
                        }))?;
                        println!(
                            "{}\t{}",
                            r["name"].as_str().unwrap_or(""),
                            r["path"].as_str().unwrap_or("")
                        );
                    } else {
                        let mut store = open_store(&opts)?;
                        let root = store
                            .add_root(name, object)
                            .map_err(|e| format!("root add: {e}"))?;
                        println!("{}\t{}", root.name, root.path);
                    }
                }
                ["remove", name] => {
                    if let Some(client) = store_daemon(path) {
                        client.request(serde_json::json!({
                            "op": "system-root", "action": "remove", "name": name,
                        }))?;
                    } else {
                        open_store(&opts)?
                            .remove_root(name)
                            .map_err(|e| format!("root remove: {e}"))?;
                    }
                }
                ["list"] => {
                    let store = ruix_store::Store::open_read_only(path)
                        .map_err(|e| format!("open store {path}: {e}"))?;
                    for root in store.list_roots().map_err(|e| format!("root list: {e}"))? {
                        println!("{}\t{}", root.name, root.path);
                    }
                }
                _ => return Err(usage().into()),
            }
        }
        "ctl" => {
            let (pos, opts) = options(rest, &["--socket"])?;
            if pos.is_empty() {
                return Err(
                    "usage: ruix ctl [--socket <path>] <status|start <name>|stop <name>|restart <name>|action <name> <action>|poweroff|reboot|halt|suspend>".into(),
                );
            }
            let socket = opts
                .get("--socket")
                .map(String::as_str)
                .unwrap_or("/run/ruix/ctl.sock");
            let response = ruix_supervisor::control(socket, &pos.join(" "))
                .map_err(|e| format!("control socket: {e}"))?;
            if response.starts_with("error:") {
                return Err(response.trim().to_owned());
            }
            print!("{response}");
        }
        "system" if rest.first().is_some_and(|arg| arg == "build") => system_build(&rest[1..])?,
        "check-repo" => {
            let (pos, opts) = options(rest, &["--scheme"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let root = PathBuf::from(opts.get("--scheme").map(String::as_str).unwrap_or("scheme"));
            let mut files = Vec::new();
            for dir in ["packages", "services", "chains"] {
                if root.join(dir).is_dir() {
                    scheme_files(&root.join(dir), &mut files)?;
                }
            }
            files.sort();
            for f in &files {
                ruix_evaluator::evaluate_file(f).map_err(|e| format!("check-repo: {e}"))?;
                println!("checked {}", f.display());
            }
            println!("checked {} module(s)", files.len());
        }
        "check-recipes" => {
            let (pos, opts) = options(rest, &["--scheme"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let root = PathBuf::from(opts.get("--scheme").map(String::as_str).unwrap_or("scheme"));
            // Recipe libraries (lib/) and entry modules (chains/, and any
            // packages/) must all pass the lint: no literal store paths or
            // raw derivation IDs.
            let mut libraries = Vec::new();
            let mut modules = Vec::new();
            if root.join("lib").is_dir() {
                scheme_files(&root.join("lib"), &mut libraries)?;
            }
            for dir in ["chains", "packages"] {
                if root.join(dir).is_dir() {
                    scheme_files(&root.join(dir), &mut modules)?;
                }
            }
            // Operating-system entries.
            let mut systems = Vec::new();
            if root.join("systems").is_dir() {
                scheme_files(&root.join("systems"), &mut systems)?;
            }
            libraries.sort();
            modules.sort();
            systems.sort();
            let mut lint_errors = Vec::new();
            for f in libraries.iter().chain(&modules).chain(&systems) {
                let text = fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
                for finding in ruix_evaluator::lint_recipe_text(&text) {
                    lint_errors.push(format!("{}: {finding}", f.display()));
                }
            }
            if !lint_errors.is_empty() {
                return Err(format!("check-recipes: {}", lint_errors.join("\n")));
            }
            for f in &libraries {
                ruix_evaluator::check_library(f).map_err(|e| format!("check-recipes: {e}"))?;
                println!("checked library {}", f.display());
            }
            for f in &modules {
                ruix_evaluator::evaluate_file(f).map_err(|e| format!("check-recipes: {e}"))?;
                println!("checked {}", f.display());
            }
            for f in &systems {
                ruix_evaluator::evaluate_operating_system_file(f)
                    .map_err(|e| format!("check-recipes: {e}"))?;
                println!("checked system {}", f.display());
            }
            println!(
                "checked {} library file(s) and {} recipe module(s)",
                libraries.len(),
                modules.len()
            );
        }
        "eval" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let p = ruix_evaluator::evaluate_file(Path::new(&pos[0]))
                .map_err(|e| format!("eval: {e}"))?;
            println!(
                "{}",
                String::from_utf8(
                    ruix_common::canonical_json(&p).map_err(|e| format!("eval: encode IR: {e}"))?
                )
                .map_err(|e| format!("eval: encode IR: {e}"))?
            );
        }
        "seeds" => seeds_command(rest)?,
        "closure" => {
            let (roots, opts) = options(rest, &["--store"])?;
            if roots.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let store = ruix_store::Store::open(path).map_err(|e| format!("open store: {e}"))?;
            for logical in store.closure(&roots).map_err(|e| format!("closure: {e}"))? {
                println!("{logical}");
            }
        }
        "unpack-source" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let format = match pos[2].as_str() {
                "tar" => ruix_store::ArchiveFormat::Tar,
                "tar.gz" => ruix_store::ArchiveFormat::TarGz,
                "tar.xz" => ruix_store::ArchiveFormat::TarXz,
                _ => {
                    return Err(
                        "unsupported archive format (expected tar, tar.gz, or tar.xz)".into(),
                    );
                }
            };
            ruix_store::unpack_archive(Path::new(&pos[0]), Path::new(&pos[1]), format)
                .map_err(|e| format!("unpack-source: {e}"))?;
        }
        "fetch-source" => {
            let (pos, opts) = options(rest, &["--store", "--kind"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("open store: {e}"))?;
            let result = store
                .fetch_source_with(&pos[0], &pos[1], &pos[2], seed_content(&opts)?)
                .map_err(|e| format!("fetch-source: {e}"))?;
            println!("{result}");
        }
        "import-seed" => {
            let (pos, opts) = options(rest, &["--store", "--kind"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("open store: {e}"))?;
            let result = store
                .import_seed_with(&pos[0], &pos[1], &pos[2], seed_content(&opts)?)
                .map_err(|e| format!("import-seed: {e}"))?;
            println!("{result}");
        }
        "publish" => {
            let (paths, opts) = options(rest, &["--store", "--secret-key", "--to", "--part-size"])?;
            let (Some(key), Some(to)) = (opts.get("--secret-key"), opts.get("--to")) else {
                return Err(usage().into());
            };
            if paths.is_empty() {
                return Err(usage().into());
            }
            let text = fs::read_to_string(key).map_err(|e| format!("{key}: {e}"))?;
            let key = ruix_substitute::keys::SecretKey::parse(&text)
                .map_err(|e| format!("secret key: {e}"))?;
            let part_size = match opts.get("--part-size") {
                Some(n) => n.parse().map_err(|_| format!("invalid --part-size {n}"))?,
                None => ruix_substitute::pack::DEFAULT_PART_SIZE,
            };
            let store = ruix_store::Store::open_read_only(
                opts.get("--store").map(String::as_str).unwrap_or(".ruix"),
            )
            .map_err(|e| format!("open store: {e}"))?;
            let written = store
                .publish(&paths, &key, Path::new(to), part_size)
                .map_err(|e| format!("publish: {e}"))?;
            for path in &written {
                println!("{path}");
            }
            eprintln!("published {} output(s) to {to}", written.len());
        }
        "substitute-key" if rest.first().is_some_and(|w| w == "resign") => {
            // Re-sign info documents signed by a classical key with a
            // post-quantum one, in place.
            let (pos, opts) = options(&rest[1..], &["--legacy-key", "--secret-key"])?;
            let (Some(legacy), Some(secret)) = (opts.get("--legacy-key"), opts.get("--secret-key"))
            else {
                return Err(usage().into());
            };
            let legacy = fs::read_to_string(legacy).map_err(|e| format!("{legacy}: {e}"))?;
            let legacy = legacy
                .lines()
                .find(|l| !l.trim().is_empty() && !l.starts_with('#'))
                .ok_or("no legacy key")?
                .to_owned();
            let key = ruix_substitute::keys::SecretKey::parse(
                &fs::read_to_string(secret).map_err(|e| format!("{secret}: {e}"))?,
            )
            .map_err(|e| format!("{secret}: {e}"))?;
            for file in &pos {
                let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                let mut info = ruix_substitute::info::Info::parse(&text)
                    .map_err(|e| format!("{file}: {e}"))?;
                info.resign(&legacy, &key)
                    .map_err(|e| format!("{file}: not validly signed by the legacy key ({e})"))?;
                let new = info.to_text().map_err(|e| format!("{file}: {e}"))?;
                let tmp = format!("{file}.resign");
                fs::write(&tmp, new).map_err(|e| format!("{tmp}: {e}"))?;
                fs::rename(&tmp, file).map_err(|e| format!("{file}: {e}"))?;
            }
            eprintln!("re-signed {} document(s) with {}", pos.len(), key.name);
        }
        "substitute-key" => {
            let (pos, opts) = options(rest, &["--secret-out"])?;
            let words: Vec<&str> = pos.iter().map(String::as_str).collect();
            let (["generate", name], Some(out)) = (words.as_slice(), opts.get("--secret-out"))
            else {
                return Err(usage().into());
            };
            let key = ruix_substitute::keys::SecretKey::generate(name)
                .map_err(|e| format!("generate key: {e}"))?;
            {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(out)
                    .map_err(|e| format!("{out}: {e}"))?;
                writeln!(file, "{}", key.to_text()).map_err(|e| format!("{out}: {e}"))?;
            }
            println!("{}", key.public().to_text());
        }
        "log" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let store =
                ruix_store::Store::open_read_only(path).map_err(|e| format!("open store: {e}"))?;
            let log = store
                .build_log(&pos[0])
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("no build log kept for {}", pos[0]))?;
            let mut file = fs::File::open(&log).map_err(|e| format!("{}: {e}", log.display()))?;
            std::io::copy(&mut file, &mut std::io::stdout()).map_err(|e| e.to_string())?;
        }
        "build" => {
            let (rest, flags) = take_flags(rest, BUILD_FLAGS)?;
            let (pos, opts) = options(&rest, BUILD_COMMAND_OPTIONS)?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            // Evaluate and validate before opening the store or starting a builder.
            let plan = ruix_evaluator::evaluate_file(Path::new(&pos[0]))
                .map_err(|e| format!("evaluate module: {e}"))?;
            let mut store = build_plan(&plan, &opts, &flags)?;
            // Replacement outputs are roots only so that they are built.
            let added: Vec<&ruix_common::OutputRef> =
                plan.replacements.iter().map(|r| &r.new).collect();
            let mut paths = Vec::new();
            for root in plan.roots.iter().filter(|r| !added.contains(r)) {
                let meta = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| format!("read root output: {e}"))?
                    .ok_or("missing root output")?;
                paths.push(meta.path);
            }
            let finals = if flags.contains("--no-grafts") {
                paths.iter().map(|p| (p.clone(), p.clone())).collect()
            } else {
                let bwrap = Path::new(
                    opts.get("--bwrap")
                        .map(String::as_str)
                        .unwrap_or("/usr/bin/bwrap"),
                );
                apply_grafts(&mut store, &plan, &paths, bwrap)?
            };
            for path in &paths {
                println!("{}", finals[path]);
            }
            if flags.contains("--check") {
                check_roots(&store, &plan, &opts)?;
            }
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}
const BUILD_FLAGS: &[&str] = &[
    "--no-substitutes",
    "--keep-failed",
    "--keep-going",
    "--no-grafts",
    "--check",
];

/// `ruix build --check`: rebuild each root derivation (not builtins) in a
/// scratch store and compare with the registered outputs.
fn check_roots(
    store: &ruix_store::Store,
    plan: &ruix_common::BuildPlan,
    opts: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let bwrap = Path::new(
        opts.get("--bwrap")
            .map(String::as_str)
            .unwrap_or("/usr/bin/bwrap"),
    );
    let added: Vec<&ruix_common::OutputRef> = plan.replacements.iter().map(|r| &r.new).collect();
    let mut ids: Vec<&str> = plan
        .roots
        .iter()
        .filter(|r| !added.contains(r))
        .map(|r| r.id.as_str())
        .collect();
    ids.sort();
    ids.dedup();
    let mut differ = 0;
    for id in ids {
        let d = plan
            .derivations
            .iter()
            .find(|d| d.id().ok().as_deref() == Some(id))
            .ok_or("root derivation missing")?;
        if d.is_builtin() {
            continue;
        }
        let mismatches = store
            .check_rebuild(plan, id, bwrap)
            .map_err(|e| format!("check {}: {e}", d.name))?;
        if mismatches.is_empty() {
            eprintln!("ruix: {} is reproducible (rebuilt bit for bit)", d.name);
        }
        for m in mismatches {
            differ += 1;
            println!(
                "differs {}: registered content {}, rebuilt {}",
                m.path, m.registered, m.rebuilt
            );
        }
    }
    if differ > 0 {
        return Err(format!("{differ} output(s) differ when rebuilt"));
    }
    Ok(())
}

/// `ruix challenge <store-path|module.scm>... [--store DIR] [substitute
/// options]`: compare registered outputs with what each substitute server
/// signs for them, as `guix challenge` does.
fn challenge(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = take_flags(rest, &[])?;
    let (pos, opts) = options(
        &rest,
        &[
            "--store",
            "--substitute-urls",
            "--trusted-keys",
            "--substitutes",
        ],
    )?;
    if pos.is_empty() {
        return Err(usage().into());
    }
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
    let substituter = substituter(&opts, &flags)?
        .ok_or("challenge needs substitute servers (--substitute-urls with --trusted-keys, or --substitutes)")?;
    let mut paths = Vec::new();
    for item in &pos {
        if item.ends_with(".scm") {
            let plan = ruix_evaluator::evaluate_file(Path::new(item))
                .map_err(|e| format!("evaluate module: {e}"))?;
            for root in &plan.roots {
                if let Some(meta) = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| e.to_string())?
                {
                    paths.push(meta.path);
                }
            }
        } else {
            paths.push(item.clone());
        }
    }
    let (mut same, mut differ, mut absent) = (0, 0, 0);
    for p in &paths {
        let local = store
            .output_hash(p)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{p} is not a built output in {path}"))?;
        for (server, claim) in substituter.claims(p) {
            match claim {
                Ok(Some(hash)) if hash == local => {
                    same += 1;
                    println!("same {p}\n  {server}: {hash}");
                }
                Ok(Some(hash)) => {
                    differ += 1;
                    println!("differs {p}\n  local: {local}\n  {server}: {hash}");
                }
                Ok(None) => absent += 1,
                Err(e) => {
                    absent += 1;
                    eprintln!("ruix: {server}: {p}: {e}");
                }
            }
        }
    }
    eprintln!(
        "ruix challenge: {} path(s): {same} the same, {differ} different, {absent} not available",
        paths.len()
    );
    if differ > 0 {
        return Err(format!(
            "{differ} substitute(s) differ from the local build"
        ));
    }
    Ok(())
}

/// Apply `plan`'s replacements (Phase 17) to `roots` (store paths) in
/// `store`: each root's final path, grafted if its run-time closure holds
/// a replaced output.
fn apply_grafts(
    store: &mut ruix_store::Store,
    plan: &ruix_common::BuildPlan,
    roots: &[String],
    bwrap: &Path,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let path = |store: &ruix_store::Store, r: &ruix_common::OutputRef| -> Result<String, String> {
        Ok(store
            .output_metadata(&r.id, &r.output)
            .map_err(|e| e.to_string())?
            .ok_or("missing replacement output")?
            .path)
    };
    let mut replacements = std::collections::BTreeMap::new();
    for r in &plan.replacements {
        // A replaced output that was never built is in no closure.
        if store
            .output_metadata(&r.old.id, &r.old.output)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            continue;
        }
        replacements.insert(path(store, &r.old)?, path(store, &r.new)?);
    }
    if replacements.is_empty() {
        return Ok(roots.iter().map(|r| (r.clone(), r.clone())).collect());
    }
    let finals = store
        .graft_closure(roots, &replacements, bwrap)
        .map_err(|e| format!("graft: {e}"))?;
    for (root, grafted) in &finals {
        if root != grafted {
            eprintln!("ruix: grafted {root} -> {grafted}");
        }
    }
    Ok(finals)
}
/// `ruix build`'s options: [`BUILD_OPTIONS`] and the build settings.
const BUILD_COMMAND_OPTIONS: &[&str] = &[
    "--store",
    "--bwrap",
    "--substitute-urls",
    "--trusted-keys",
    "--substitutes",
    "--max-silent-time",
    "--timeout",
    "--source-mirrors",
];

/// Build `plan` in the store `--store` (default `.ruix`) with `ruix
/// build`'s options; returns the store.
fn build_plan(
    plan: &ruix_common::BuildPlan,
    opts: &std::collections::BTreeMap<String, String>,
    flags: &std::collections::BTreeSet<String>,
) -> Result<ruix_store::Store, String> {
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let mut store = ruix_store::Store::open(path).map_err(|e| format!("open store: {e}"))?;
    let bwrap = Path::new(
        opts.get("--bwrap")
            .map(String::as_str)
            .unwrap_or("/usr/bin/bwrap"),
    );
    let substituter = substituter(opts, flags)?;
    let mut settings = build_settings(opts, flags)?;
    settings.unpack_tool = unpack_tool(bwrap);
    store.set_build_settings(settings);
    let result = store
        .build_with(plan, bwrap, substituter.as_ref())
        .map_err(|e| format!("build: {e}"))?;
    eprintln!(
        "built {}, substituted {}, reused {} derivation(s)",
        result.built.len(),
        result.substituted.len(),
        result.reused.len()
    );
    if !result.failed.is_empty() {
        for (id, error) in &result.failed {
            eprintln!("ruix: failed {id}: {error}");
        }
        return Err(format!("{} derivation(s) failed", result.failed.len()));
    }
    Ok(store)
}

/// Point an evaluated system at its grafted packages: every reference to a
/// root that was grafted (in the manifest and its roots) becomes the graft
/// (same length). The `replaced:` and `security:` provenance records keep
/// naming the originals.
fn graft_manifest(
    os: &mut ruix_evaluator::OperatingSystem,
    finals: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let changed: Vec<(String, String)> = finals
        .iter()
        .filter(|(a, b)| a != b)
        .map(|(a, b)| {
            (
                a.trim_start_matches("/ruix/store/").to_owned(),
                b.trim_start_matches("/ruix/store/").to_owned(),
            )
        })
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    let kept: std::collections::BTreeMap<String, String> = os
        .manifest
        .provenance
        .iter()
        .filter(|(k, _)| k.starts_with("replaced:") || k.starts_with("security:"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    os.manifest.provenance.retain(|k, _| !kept.contains_key(k));
    let mut text = serde_json::to_string(&(&os.manifest, &os.roots)).map_err(|e| e.to_string())?;
    for (old, new) in &changed {
        text = text.replace(old, new);
    }
    let (manifest, roots): (
        ruix_common::SystemManifest,
        std::collections::BTreeMap<String, String>,
    ) = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    os.manifest = manifest;
    os.manifest.provenance.extend(kept);
    os.roots = roots;
    Ok(())
}

/// `ruix system build <os.scm> [build options]`: evaluate an
/// `operating-system`, build (or substitute) every package it refers to
/// and create its generation. Prints the generation's ID.
fn system_build(rest: &[String]) -> Result<(), String> {
    let (rest, dry_run) = take_flags(rest, &["--dry-run"])?;
    let (rest, flags) = take_flags(&rest, BUILD_FLAGS)?;
    let (pos, opts) = options(&rest, BUILD_COMMAND_OPTIONS)?;
    let [file] = pos.as_slice() else {
        return Err(usage().into());
    };
    let mut os = ruix_evaluator::evaluate_operating_system_file(Path::new(file))
        .map_err(|e| format!("evaluate operating system: {e}"))?;
    // The channel commits it was built from (`ruix system describe`, and
    // the downgrade check of `switch` and `deploy`).
    for (name, dir) in USED_CHANNELS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
    {
        if let Some(commit) = channel_commit(dir) {
            os.manifest
                .provenance
                .insert(format!("channel:{name}"), commit);
        }
    }
    if !dry_run.is_empty() {
        // The generation's packages, and which the store lacks.
        let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
        let store = ruix_store::Store::open_read_only(path).ok();
        for store_path in os.roots.values() {
            let present = store
                .as_ref()
                .and_then(|s| s.backing_path(store_path).ok())
                .is_some_and(|p| p.exists());
            println!(
                "{} {store_path}",
                if present { "present" } else { "missing" }
            );
        }
        return Ok(());
    }
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    if let Some(client) = store_daemon(path) {
        if !os.plan.replacements.is_empty() && !flags.contains("--no-grafts") {
            return Err(
                "this system has replacements, and grafting through the daemon is not supported yet; build it in a store of your own, or with --no-grafts"
                    .into(),
            );
        }
        // The daemon builds with its own substitutes and sandbox.
        let response = client.request(serde_json::json!({"op": "build", "plan": os.plan}))?;
        if let Some(failed) = response["failed"].as_array().filter(|f| !f.is_empty()) {
            let errors: Vec<&str> = failed.iter().filter_map(|f| f["error"].as_str()).collect();
            return Err(format!("build: {}", errors.join("; ")));
        }
    } else {
        let mut store = build_plan(&os.plan, &opts, &flags)?;
        if !flags.contains("--no-grafts") {
            let bwrap = Path::new(
                opts.get("--bwrap")
                    .map(String::as_str)
                    .unwrap_or("/usr/bin/bwrap"),
            );
            let roots: Vec<String> = os.roots.values().cloned().collect();
            let finals = apply_grafts(&mut store, &os.plan, &roots, bwrap)?;
            graft_manifest(&mut os, &finals)?;
        }
    }
    let (id, generation) = create_generation(path, &os.manifest, Some(&os.roots))?;
    eprintln!("ruix: generation {generation}");
    println!("{id}");
    Ok(())
}

/// The daemon serving the store at `path`, when this process must change
/// that store through it: the daemon's account owns it and we do not.
pub(crate) fn store_daemon(path: &str) -> Option<daemon::Client> {
    use std::os::unix::fs::MetadataExt;
    let owner = fs::metadata(path).ok()?.uid();
    if owner == unsafe { libc::geteuid() } {
        return None;
    }
    let client = daemon::Client::find()?;
    client.serves(path).then_some(client)
}

/// Create a generation in the store at `path`, directly or through its
/// daemon. Returns the generation's ID and path.
pub(crate) fn create_generation(
    path: &str,
    manifest: &ruix_common::SystemManifest,
    roots: Option<&std::collections::BTreeMap<String, String>>,
) -> Result<(String, String), String> {
    if let Some(client) = store_daemon(path) {
        let response = client.request(serde_json::json!({
            "op": "create-generation",
            "manifest": manifest,
            "roots": roots,
        }))?;
        return Ok((
            response["id"].as_str().unwrap_or_default().to_owned(),
            response["path"].as_str().unwrap_or_default().to_owned(),
        ));
    }
    let mut store = ruix_store::Store::open(path).map_err(|e| format!("open store: {e}"))?;
    let generation = match roots {
        Some(roots) => store.create_generation_with_roots(manifest, roots),
        None => store.create_generation(manifest),
    }
    .map_err(|e| format!("create generation: {e}"))?;
    Ok((generation.id, generation.path))
}

/// This `ruix` executable, to unpack archives inside the build sandbox,
/// if Bubblewrap at `bwrap` can make one here; else `None` (archives are
/// unpacked in this process), with a warning.
pub(crate) fn unpack_tool(bwrap: &Path) -> Option<PathBuf> {
    // The probe runs Bubblewrap itself (by absolute path): a ruix machine
    // has no /bin/true, and services may have no PATH.
    let probe = std::process::Command::new(bwrap)
        .args(["--unshare-user", "--unshare-net", "--ro-bind", "/", "/"])
        .arg(bwrap)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output();
    let problem = match probe {
        Ok(out) if out.status.success() => None,
        Ok(out) => Some(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
        Err(e) => Some(e.to_string()),
    };
    if let Some(problem) = problem {
        // What exactly failed, for the warning.
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(bwrap.as_os_str().as_bytes()).unwrap_or_default();
        let access = unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0;
        let readable = fs::File::open(bwrap).is_ok();
        let null = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")
            .is_ok();
        let plain = std::process::Command::new(bwrap)
            .arg("--version")
            .output()
            .map(|o| o.status.to_string())
            .unwrap_or_else(|e| e.to_string());
        eprintln!(
            "ruix: warning: Bubblewrap at {} cannot make a sandbox here ({problem}; executable: {access}, readable: {readable}, /dev/null: {null}, plain run: {plain}); archives are unpacked in this process",
            bwrap.display()
        );
        return None;
    }
    std::env::current_exe().ok()
}

/// Print a verification report; fail if anything is still corrupt.
fn print_verify(
    checked: u64,
    corrupt: &[(String, String)],
    repaired: &[String],
) -> Result<(), String> {
    for (path, problem) in corrupt {
        let state = if repaired.contains(path) {
            "repaired"
        } else {
            "corrupt"
        };
        println!("{state}\t{path}\t{problem}");
    }
    let left = corrupt.len() - repaired.len();
    eprintln!(
        "checked {checked} store item(s): {} corrupt, {} repaired",
        corrupt.len(),
        repaired.len()
    );
    if left > 0 {
        return Err(format!("{left} store item(s) are corrupt"));
    }
    Ok(())
}

/// `ruix store verify [--repair]`: check every output and seed against
/// its hash; with `--repair`, replace corrupt ones from trusted
/// substitutes and source origins or mirrors.
fn store_verify(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = take_flags(rest, &["--repair", "--no-substitutes"])?;
    let (pos, opts) = options(
        &rest,
        &[
            "--store",
            "--substitute-urls",
            "--trusted-keys",
            "--substitutes",
            "--source-mirrors",
        ],
    )?;
    if !pos.is_empty() {
        return Err(usage().into());
    }
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let repair = flags.contains("--repair");
    if repair && let Some(client) = store_daemon(path) {
        let r = client.request(serde_json::json!({"op": "verify", "repair": true}))?;
        let corrupt: Vec<(String, String)> =
            serde_json::from_value(r["corrupt"].clone()).map_err(|e| e.to_string())?;
        let repaired: Vec<String> =
            serde_json::from_value(r["repaired"].clone()).map_err(|e| e.to_string())?;
        return print_verify(r["checked"].as_u64().unwrap_or(0), &corrupt, &repaired);
    }
    let report = if repair {
        let mut store = open_store(&opts)?;
        let substituter = substituter(&opts, &flags)?;
        let mirrors = build_settings(&opts, &flags)?.source_mirrors;
        store.verify_store(Some(ruix_store::Repair {
            substituter: substituter.as_ref(),
            source_mirrors: &mirrors,
        }))
    } else {
        ruix_store::Store::open_read_only(path)
            .map_err(|e| format!("open store {path}: {e}"))?
            .verify_store(None)
    }
    .map_err(|e| format!("verify: {e}"))?;
    print_verify(report.checked as u64, &report.corrupt, &report.repaired)
}

/// Build settings from `--max-silent-time`, `--timeout` (seconds; 0 for
/// no limit), `--keep-failed` and `--keep-going`.
pub(crate) fn build_settings(
    opts: &std::collections::BTreeMap<String, String>,
    flags: &std::collections::BTreeSet<String>,
) -> Result<ruix_store::BuildSettings, String> {
    let seconds = |name: &str| -> Result<Option<std::time::Duration>, String> {
        match opts.get(name) {
            None => Ok(None),
            Some(v) => {
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("{name}: expected seconds, got {v:?}"))?;
                Ok((n > 0).then(|| std::time::Duration::from_secs(n)))
            }
        }
    };
    let mut source_mirrors: Vec<String> = opts
        .get("--source-mirrors")
        .map(|m| m.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    let file = match opts.get("--substitutes") {
        Some(file) => Some(PathBuf::from(file)),
        None if flags.contains("--no-substitutes") => None,
        None => channels::config_dir()
            .map(|d| d.join("substitutes"))
            .filter(|f| f.exists()),
    };
    if let Some(file) = file {
        source_mirrors.extend(channels::read_source_mirrors(&file)?);
    }
    Ok(ruix_store::BuildSettings {
        max_silent: seconds("--max-silent-time")?,
        timeout: seconds("--timeout")?,
        cancel: None,
        keep_failed: flags.contains("--keep-failed"),
        keep_going: flags.contains("--keep-going"),
        source_mirrors,
        unpack_tool: None,
    })
}

/// Substitutes for a build: the command-line URLs and keys, else a
/// --substitutes file, else <config>/substitutes if it exists.
fn substituter(
    opts: &std::collections::BTreeMap<String, String>,
    flags: &std::collections::BTreeSet<String>,
) -> Result<Option<ruix_store::Substituter>, String> {
    let explicit = opts.contains_key("--substitute-urls")
        || opts.contains_key("--trusted-keys")
        || opts.contains_key("--substitutes");
    if flags.contains("--no-substitutes") && explicit {
        return Err("--no-substitutes excludes the other substitute options".into());
    }
    let configured = match (opts.get("--substitute-urls"), opts.get("--trusted-keys")) {
        (None, None) => {
            let file = match opts.get("--substitutes") {
                Some(file) => Some(PathBuf::from(file)),
                None if flags.contains("--no-substitutes") => None,
                None => channels::config_dir()
                    .map(|d| d.join("substitutes"))
                    .filter(|f| f.exists()),
            };
            match file {
                Some(file) => {
                    let (urls, keys) = channels::read_substitutes(&file)?;
                    eprintln!(
                        "ruix: substitutes from {} ({} server(s))",
                        file.display(),
                        urls.len()
                    );
                    Some((urls, keys, file.display().to_string()))
                }
                None => None,
            }
        }
        (Some(urls), Some(keys)) if !opts.contains_key("--substitutes") => {
            let text = fs::read_to_string(keys).map_err(|e| format!("{keys}: {e}"))?;
            Some((
                urls.split_whitespace().map(str::to_string).collect(),
                text,
                keys.clone(),
            ))
        }
        _ => {
            return Err(
                "--substitute-urls and --trusted-keys go together, without --substitutes".into(),
            );
        }
    };
    let substituter = match configured {
        None => None,
        Some((urls, keys, origin)) => {
            let trusted = ruix_store::Substituter::parse_trusted_keys(&keys)
                .map_err(|e| format!("{origin}: {e}"))?;
            Some(
                ruix_store::Substituter::new(urls, trusted)
                    .map_err(|e| format!("substitutes: {e}"))?,
            )
        }
    };
    Ok(substituter)
}

/// Options every building command accepts, with [`substituter`].
const BUILD_OPTIONS: [&str; 5] = [
    "--store",
    "--bwrap",
    "--substitute-urls",
    "--trusted-keys",
    "--substitutes",
];

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix: {e}");
            ExitCode::FAILURE
        }
    }
}

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

fn usage() -> &'static str {
    "usage: ruix build <module.scm> [--store <directory>] [--bwrap <absolute-path>]\n       ruix system build <module.scm>... [--store <directory>] [--roots <json-file>]\n       ruix import-seed <file> <sha256> <name> [--store <directory>]\n       ruix fetch-source <url> <sha256> <name> [--store <directory>]\n       ruix unpack-source <archive> <destination> <tar|tar.gz|tar.xz>\n       ruix closure <store-path>... [--store <directory>]\n       ruix check-repo [--scheme <directory>]\n       ruix check-recipes [--scheme <directory>]\n       ruix eval <module.scm>\n       ruix ctl [--socket <path>] <status|start <name>|stop <name>>"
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
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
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
fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cmd, rest) = args.split_first().ok_or_else(|| usage().to_owned())?;
    match cmd.as_str() {
        "gc" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            for object in store.gc().map_err(|e| e.to_string())? {
                println!("collected {object}");
            }
        }
        "ctl" => {
            let (pos, opts) = options(rest, &["--socket"])?;
            if pos.is_empty() {
                return Err(
                    "usage: ruix ctl [--socket <path>] <status|start <name>|stop <name>>".into(),
                );
            }
            let socket = opts
                .get("--socket")
                .map(String::as_str)
                .unwrap_or("/run/ruix/control.sock");
            let response =
                ruix_supervisor::control(socket, &pos.join(" ")).map_err(|e| e.to_string())?;
            if response.starts_with("error:") {
                return Err(response.trim().to_owned());
            }
            print!("{response}");
        }
        "system" => {
            let (sub, tail) = rest.split_first().ok_or_else(|| usage().to_owned())?;
            if sub != "build" {
                return Err(usage().into());
            }
            let (pos, opts) = options(tail, &["--store", "--roots"])?;
            if pos.is_empty() {
                return Err(usage().into());
            }
            let sources = pos
                .iter()
                .map(|p| fs::read_to_string(p).map_err(|e| format!("{p}: {e}")))
                .collect::<Result<Vec<_>, _>>()?;
            let refs = sources.iter().map(String::as_str).collect::<Vec<_>>();
            let manifest = ruix_evaluator::compose_systems(&refs).map_err(|e| e.to_string())?;
            let mut store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| e.to_string())?;
            let generation = if let Some(path) = opts.get("--roots") {
                let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let roots: std::collections::BTreeMap<String, String> =
                    serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid package roots JSON: {e}"))?;
                store.create_generation_with_roots(&manifest, &roots)
            } else {
                store.create_generation(&manifest)
            }
            .map_err(|e| e.to_string())?;
            println!("{}", generation.path);
        }
        "check-repo" => {
            let (pos, opts) = options(rest, &["--scheme"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let root = PathBuf::from(opts.get("--scheme").map(String::as_str).unwrap_or("scheme"));
            let mut files = Vec::new();
            for dir in ["packages", "services"] {
                scheme_files(&root.join(dir), &mut files)?;
            }
            files.sort();
            for f in &files {
                ruix_evaluator::evaluate_file(f).map_err(|e| e.to_string())?;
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
            let mut files = Vec::new();
            scheme_files(&root.join("packages"), &mut files)?;
            files.sort();
            for f in &files {
                ruix_evaluator::evaluate_file(f).map_err(|e| e.to_string())?;
                println!("checked {}", f.display());
            }
            println!("checked {} package recipe(s)", files.len());
        }
        "eval" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let p = ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| e.to_string())?;
            println!(
                "{}",
                String::from_utf8(ruix_common::canonical_json(&p).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?
            );
        }
        "closure" => {
            let (roots, opts) = options(rest, &["--store"])?;
            if roots.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            for logical in store.closure(&roots).map_err(|e| e.to_string())? {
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
                .map_err(|e| e.to_string())?;
        }
        "fetch-source" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let result = store
                .fetch_source(&pos[0], &pos[1], &pos[2])
                .map_err(|e| e.to_string())?;
            println!("{result}");
        }
        "import-seed" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let result = store
                .import_seed(&pos[0], &pos[1], &pos[2])
                .map_err(|e| e.to_string())?;
            println!("{result}");
        }
        "build" => {
            let (pos, opts) = options(rest, &["--store", "--bwrap"])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            // Evaluate and validate before opening the store or starting a builder.
            let plan =
                ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| e.to_string())?;
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let bwrap = Path::new(
                opts.get("--bwrap")
                    .map(String::as_str)
                    .unwrap_or("/usr/bin/bwrap"),
            );
            let result = store.build(&plan, bwrap).map_err(|e| e.to_string())?;
            eprintln!(
                "built {}, reused {} derivation(s)",
                result.built.len(),
                result.reused.len()
            );
            for root in plan.roots {
                let meta = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| e.to_string())?
                    .ok_or("missing root output")?;
                println!("{}", meta.path);
            }
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix: {e}");
            ExitCode::FAILURE
        }
    }
}

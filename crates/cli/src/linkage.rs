//! `ruix linkage` (Phase 20): which store outputs are statically linked and
//! which load libraries at run time, and against which C library.
//!
//! Every ELF file of an output is read without running it (the loader it
//! names, its needed libraries and RUNPATH, `ruix_builder::elf_requirements`).
//! A package is *static* when none of its programs or libraries needs a
//! loader or another library, *dynamic* otherwise; the C library is told by
//! the loader (glibc's `ld-linux-*`, musl's `ld-musl-*`).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// How one ELF file is linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Linking {
    /// No loader and no needed libraries.
    Static,
    /// A program run by `loader`.
    Dynamic { loader: String, needed: Vec<String> },
    /// A shared library (no loader of its own) needing others.
    Library { needed: Vec<String> },
}

pub fn classify(req: &ruix_builder::ElfRequirements) -> Linking {
    match (&req.interpreter, req.needed.is_empty()) {
        (Some(loader), _) => Linking::Dynamic {
            loader: loader.clone(),
            needed: req.needed.clone(),
        },
        (None, true) => Linking::Static,
        (None, false) => Linking::Library {
            needed: req.needed.clone(),
        },
    }
}

/// The C library a loader path belongs to.
pub fn libc_of(loader: &str) -> &'static str {
    let name = loader.rsplit('/').next().unwrap_or(loader);
    if name.starts_with("ld-linux") {
        "glibc"
    } else if name.starts_with("ld-musl") {
        "musl"
    } else {
        "other"
    }
}

/// An output's ELF files: (path inside the output, linking).
fn scan(dir: &Path, prefix: &str, out: &mut Vec<(String, Linking)>) -> Result<(), String> {
    let meta = fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let inner = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            scan(&entry.path(), &inner, out)?;
        }
        return Ok(());
    }
    if let Ok(Some(req)) = ruix_builder::elf_requirements(dir) {
        out.push((prefix.to_owned(), classify(&req)));
    }
    Ok(())
}

/// A one-line summary of an output's ELF files.
pub fn summary(files: &[(String, Linking)]) -> String {
    if files.is_empty() {
        return "no ELF files".into();
    }
    let mut libcs = BTreeSet::new();
    let mut needed = BTreeSet::new();
    let mut dynamic = 0;
    for (_, linking) in files {
        match linking {
            Linking::Static => {}
            Linking::Dynamic { loader, needed: n } => {
                dynamic += 1;
                libcs.insert(libc_of(loader));
                needed.extend(n.iter().cloned());
            }
            Linking::Library { needed: n } => {
                dynamic += 1;
                needed.extend(n.iter().cloned());
            }
        }
    }
    // Shared libraries name no loader: their C library is glibc's
    // libc.so.6 or musl's libc.so.
    if needed.contains("libc.so.6") {
        libcs.insert("glibc");
    }
    if needed.contains("libc.so") {
        libcs.insert("musl");
    }
    if dynamic == 0 {
        return format!("static ({} ELF file(s))", files.len());
    }
    let libc = if libcs.is_empty() {
        String::new()
    } else {
        format!(
            " against {}",
            libcs.into_iter().collect::<Vec<_>>().join(", ")
        )
    };
    format!(
        "dynamic{libc}: {dynamic} of {} ELF file(s) load {}",
        files.len(),
        needed.into_iter().collect::<Vec<_>>().join(" ")
    )
}

/// `ruix linkage <store-path | module.scm>... [--closure] [--files] [--store DIR]`.
pub fn linkage(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--closure", "--files"])?;
    let (pos, opts) = crate::options(&rest, &["--store"])?;
    if pos.is_empty() {
        return Err(crate::usage());
    }
    let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
    let mut paths = Vec::new();
    for item in &pos {
        if item.ends_with(".scm") {
            let plan = ruix_evaluator::evaluate_file(Path::new(item))
                .map_err(|e| format!("evaluate module: {e}"))?;
            for root in &plan.roots {
                let meta = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("{item}: a root is not built in {path}"))?;
                paths.push(meta.path);
            }
        } else {
            paths.push(item.clone());
        }
    }
    if flags.contains("--closure") {
        paths = store.closure(&paths).map_err(|e| e.to_string())?;
    }
    paths.sort();
    paths.dedup();
    let (mut statics, mut dynamics) = (0, 0);
    for p in &paths {
        let backing = store.backing_path(p).map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        scan(&backing, "", &mut files)?;
        let line = summary(&files);
        if line.starts_with("static") {
            statics += 1;
        } else if line.starts_with("dynamic") {
            dynamics += 1;
        }
        println!("{p}\t{line}");
        if flags.contains("--files") {
            for (file, linking) in &files {
                let text = match linking {
                    Linking::Static => "static".to_owned(),
                    Linking::Dynamic { loader, needed } => {
                        format!("{} via {loader}: {}", libc_of(loader), needed.join(" "))
                    }
                    Linking::Library { needed } => format!("library: {}", needed.join(" ")),
                };
                println!("  {file}\t{text}");
            }
        }
    }
    eprintln!(
        "ruix linkage: {} output(s): {statics} static, {dynamics} dynamic",
        paths.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(interpreter: Option<&str>, needed: &[&str]) -> ruix_builder::ElfRequirements {
        ruix_builder::ElfRequirements {
            interpreter: interpreter.map(str::to_owned),
            needed: needed.iter().map(|s| s.to_string()).collect(),
            search_paths: Vec::new(),
        }
    }

    #[test]
    fn outputs_are_static_or_dynamic_against_a_c_library() {
        let glibc = "/ruix/store/abc-glibc-2.44-out/lib/ld-linux-x86-64.so.2";
        let files = vec![
            ("bin/a".to_owned(), classify(&req(None, &[]))),
            (
                "bin/b".to_owned(),
                classify(&req(Some(glibc), &["libc.so.6", "libz.so.1"])),
            ),
            (
                "lib/libz.so.1".to_owned(),
                classify(&req(None, &["libc.so.6"])),
            ),
        ];
        assert_eq!(files[0].1, Linking::Static);
        assert_eq!(libc_of(glibc), "glibc");
        assert_eq!(libc_of("/lib/ld-musl-x86_64.so.1"), "musl");
        assert_eq!(
            summary(&files),
            "dynamic against glibc: 2 of 3 ELF file(s) load libc.so.6 libz.so.1"
        );
        assert_eq!(summary(&files[..1]), "static (1 ELF file(s))");
        assert_eq!(summary(&[]), "no ELF files");
    }
}

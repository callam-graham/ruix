//! Execute a derivation with only its declared inputs in Linux namespaces.
use ruix_common::{Derivation, Input, Output};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use thiserror::Error;

/// ELF runtime requirements extracted without executing the inspected file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElfRequirements {
    pub interpreter: Option<String>,
    pub needed: Vec<String>,
    pub search_paths: Vec<String>,
}

/// Read the ELF interpreter, DT_NEEDED entries, and RPATH/RUNPATH.
/// Non-ELF inputs return `Ok(None)` so callers can handle scripts separately.
pub fn elf_requirements(path: &Path) -> Result<Option<ElfRequirements>, Error> {
    let bytes = std::fs::read(path)?;
    if bytes.get(..4) != Some(b"\x7fELF") {
        return Ok(None);
    }
    let elf = goblin::elf::Elf::parse(&bytes)
        .map_err(|e| Error::Invalid(format!("invalid ELF {}: {e}", path.display())))?;
    Ok(Some(ElfRequirements {
        interpreter: elf.interpreter.map(str::to_owned),
        needed: elf.libraries.iter().map(|s| (*s).to_owned()).collect(),
        search_paths: elf
            .rpaths
            .iter()
            .chain(elf.runpaths.iter())
            .flat_map(|s| s.split(':'))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    }))
}

/// Check that every declared dynamic dependency exists in the provided runtime
/// roots. Search paths are interpreted relative to each root (or as absolute
/// paths under it); no host library directories are consulted.
pub fn audit_elf(path: &Path, runtime_roots: &[PathBuf]) -> Result<(), Error> {
    let mut pending = vec![path.to_path_buf()];
    let mut visited = std::collections::BTreeSet::new();
    while let Some(current) = pending.pop() {
        let current = std::fs::canonicalize(&current).unwrap_or(current);
        if !visited.insert(current.clone()) {
            continue;
        }
        let Some(req) = elf_requirements(&current)? else {
            continue;
        };
        if let Some(interpreter) = &req.interpreter {
            let rel = interpreter.trim_start_matches('/');
            let found = runtime_roots
                .iter()
                .map(|root| root.join(rel))
                .find(|p| p.is_file())
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "{}: missing ELF interpreter {interpreter}",
                        current.display()
                    ))
                })?;
            pending.push(found);
        }
        for needed in &req.needed {
            let mut candidates = Vec::new();
            for search in &req.search_paths {
                let search = search.replace(
                    "$ORIGIN",
                    current
                        .parent()
                        .unwrap_or(Path::new("."))
                        .to_str()
                        .unwrap_or("."),
                );
                candidates.push(PathBuf::from(search.trim_start_matches('/')).join(needed));
            }
            for search in [
                "lib",
                "lib64",
                "usr/lib",
                "usr/lib64",
                "lib/x86_64-linux-gnu",
            ] {
                candidates.push(PathBuf::from(search).join(needed));
            }
            candidates.push(PathBuf::from(needed));
            let found = runtime_roots
                .iter()
                .flat_map(|root| candidates.iter().map(move |p| root.join(p)))
                .find(|p| p.is_file())
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "{}: unresolved DT_NEEDED {needed}",
                        current.display()
                    ))
                })?;
            pending.push(found);
        }
    }
    Ok(())
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("sandbox setup or execution failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("sandboxed builder failed: {0}")]
    Failed(std::process::ExitStatus),
    #[error("invalid sandbox input: {0}")]
    Invalid(String),
}
/// Encode arbitrary valid IR labels injectively as environment variable suffixes.
pub fn label_env(prefix: &str, label: &str) -> String {
    format!(
        "RUIX_{prefix}_{}",
        label
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
    )
}
/// `inputs` maps logical paths to already verified backing objects. `scratch_store`
/// is a fresh empty directory; only this directory and input mounts are exposed.
pub fn run(
    derivation: &Derivation,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    scratch_store: &Path,
    bwrap: &Path,
) -> Result<(), Error> {
    if derivation.network
        && (derivation.outputs.len() != 1
            || !derivation
                .outputs
                .values()
                .all(|o| matches!(o, Output::Fixed { .. })))
    {
        return Err(Error::Invalid(
            "network access requires exactly one fixed output".into(),
        ));
    }
    if !bwrap.is_absolute() {
        return Err(Error::Invalid("bubblewrap path must be absolute".into()));
    }
    let input = labels
        .get(&derivation.builder.input)
        .ok_or_else(|| Error::Invalid("missing builder input".into()))?;
    let builder = match derivation.inputs.get(&derivation.builder.input) {
        Some(Input::Seed { .. } | Input::SeedTree { .. }) => input.clone(),
        Some(Input::Derivation { .. }) => format!("{input}/{}", derivation.builder.path),
        None => return Err(Error::Invalid("missing builder declaration".into())),
    };
    // Resolve the builder's ELF closure against a virtual view containing only
    // declared inputs and runtime mounts. This fails before entering bwrap when
    // an interpreter or DT_NEEDED library is absent from the declaration.
    let runtime_view = tempfile::tempdir()?;
    for (logical, host) in inputs {
        let target = runtime_view.path().join(logical.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::metadata(host)?.is_dir() {
            std::os::unix::fs::symlink(host, &target)?;
        } else {
            std::os::unix::fs::symlink(host, &target)?;
        }
    }
    for (destination, mount) in &derivation.mounts {
        let logical = labels
            .get(&mount.input)
            .ok_or_else(|| Error::Invalid(format!("missing runtime input {}", mount.input)))?;
        let base = inputs
            .get(logical)
            .ok_or_else(|| Error::Invalid(format!("missing runtime object {logical}")))?;
        let source = if mount.path == "self" {
            base.clone()
        } else {
            base.join(&mount.path)
        };
        let target = runtime_view
            .path()
            .join(destination.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(source, target)?;
    }
    for host in inputs.values() {
        if std::fs::metadata(host)?.is_file() && elf_requirements(host)?.is_some() {
            audit_elf(host, &[runtime_view.path().to_path_buf()])?;
        }
    }
    if Path::new(&builder).is_file() {
        audit_elf(Path::new(&builder), &[runtime_view.path().to_path_buf()])?;
    }
    let mut cmd = Command::new(bwrap);
    cmd.env_clear()
        .stdin(Stdio::null())
        .args([
            "--unshare-user",
            "--unshare-pid",
            "--unshare-uts",
            "--unshare-ipc",
            "--uid",
            "0",
            "--gid",
            "0",
            "--hostname",
            "ruix-build",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--dir",
            "/ruix",
            "--bind",
        ])
        .arg(scratch_store)
        .arg("/ruix/store")
        .args([
            "--dir",
            "/tmp",
            "--dir",
            "/dev",
            "--dev-bind",
            "/dev/null",
            "/dev/null",
            "--chdir",
            "/tmp",
            "--setenv",
            "SOURCE_DATE_EPOCH",
            "1",
        ]);
    if !derivation.network {
        cmd.arg("--unshare-net");
    }
    for (logical, host) in inputs {
        cmd.arg("--ro-bind").arg(host).arg(logical);
    }
    if !derivation.mounts.is_empty() {
        cmd.args([
            "--dir",
            "/bin",
            "--dir",
            "/lib",
            "--dir",
            "/lib64",
            "--dir",
            "/etc",
            "--dir",
            "/etc/ssl",
            "--dir",
            "/etc/ssl/certs",
        ]);
    }
    for (destination, mount) in &derivation.mounts {
        let logical = labels
            .get(&mount.input)
            .ok_or_else(|| Error::Invalid(format!("missing runtime input {}", mount.input)))?;
        let base = inputs
            .get(logical)
            .ok_or_else(|| Error::Invalid(format!("missing runtime object {logical}")))?;
        let base = std::fs::canonicalize(base)?;
        let source = if mount.path == "self" {
            base.clone()
        } else {
            std::fs::canonicalize(base.join(&mount.path))?
        };
        if !source.starts_with(&base) {
            return Err(Error::Invalid(format!(
                "runtime mount escapes declared input: {destination}"
            )));
        }
        let metadata = std::fs::metadata(&source)?;
        match destination.as_str() {
            "/lib64/ld-linux-x86-64.so.2"
            | "/lib/ld-musl-x86_64.so.1"
            | "/bin/sh"
            | "/etc/resolv.conf"
            | "/etc/ssl/certs/ca-certificates.crt"
                if metadata.is_file() =>
            {
                ()
            }
            "/lib/x86_64-linux-gnu" if metadata.is_dir() => (),
            _ => {
                return Err(Error::Invalid(format!(
                    "invalid runtime mount type or destination: {destination}"
                )));
            }
        }
        cmd.arg("--ro-bind").arg(source).arg(destination);
    }
    for (label, logical) in labels {
        cmd.arg("--setenv")
            .arg(label_env("INPUT", label))
            .arg(logical);
    }
    for name in derivation.outputs.keys() {
        let path = derivation
            .output_path(name)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        cmd.arg("--setenv").arg(label_env("OUTPUT", name)).arg(path);
    }
    for (key, value) in &derivation.env {
        cmd.arg("--setenv").arg(key).arg(value);
    }
    let status = cmd.arg("--").arg(builder).args(&derivation.args).status()?;
    if !status.success() {
        return Err(Error::Failed(status));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruix_common::{BuilderRef, Output};
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn elf_audit_reads_interpreter_and_rejects_missing_runtime() {
        let executable = Path::new("/bin/ls");
        let requirements = elf_requirements(executable).unwrap().unwrap();
        assert!(requirements.interpreter.is_some());
        assert!(!requirements.needed.is_empty());
        let error = audit_elf(executable, &[]).unwrap_err();
        assert!(error.to_string().contains("missing ELF interpreter"));
    }

    #[test]
    fn elf_parser_rejects_truncated_elf_and_ignores_scripts() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("bad");
        fs::write(&file, b"\x7fELF\x02").unwrap();
        assert!(elf_requirements(&file).is_err());
        fs::write(&file, b"#!/bin/sh\n").unwrap();
        assert_eq!(elf_requirements(&file).unwrap(), None);
    }

    #[test]
    fn mount_source_cannot_escape_declared_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir(&tree).unwrap();
        symlink("/etc", tree.join("escape")).unwrap();
        let logical = "/ruix/store/test".to_string();
        let derivation = Derivation {
            network: false,
            name: "mount-test".into(),
            system: "x86_64-unknown-linux-gnu".into(),
            builder: BuilderRef {
                input: "tree".into(),
                path: "bin/builder".into(),
            },
            args: vec![],
            env: BTreeMap::new(),
            inputs: BTreeMap::from([(
                "tree".into(),
                Input::Derivation {
                    id: "a".repeat(64),
                    output: "out".into(),
                },
            )]),
            outputs: BTreeMap::from([("out".into(), Output::Ordinary)]),
            mounts: BTreeMap::from([(
                "/lib/x86_64-linux-gnu".into(),
                ruix_common::RuntimeMount {
                    input: "tree".into(),
                    path: "escape".into(),
                },
            )]),
            phases: vec![],
        };
        let inputs = BTreeMap::from([(logical.clone(), tree)]);
        let labels = BTreeMap::from([("tree".into(), logical)]);
        let error = run(
            &derivation,
            &inputs,
            &labels,
            tmp.path(),
            Path::new("/usr/bin/bwrap"),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("escapes declared input"),
            "{error}"
        );
    }
}

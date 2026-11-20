//! Execute a derivation with only its declared inputs in Linux namespaces.
use ruix_common::{Derivation, Input, Output};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use thiserror::Error;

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
        Some(Input::Seed { .. }) => input.clone(),
        Some(Input::Derivation { .. }) => format!("{input}/{}", derivation.builder.path),
        None => return Err(Error::Invalid("missing builder declaration".into())),
    };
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

//! Execute a derivation with only its declared inputs in Linux namespaces.
use ruix_common::{Derivation, Input};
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
            "--unshare-net",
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
            "--chdir",
            "/tmp",
            "--setenv",
            "SOURCE_DATE_EPOCH",
            "1",
        ]);
    for (logical, host) in inputs {
        cmd.arg("--ro-bind").arg(host).arg(logical);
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

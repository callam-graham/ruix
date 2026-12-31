//! Execute a derivation with only its declared inputs in Linux namespaces.
mod audit;
mod safefs;
mod supervise;

pub use supervise::{Control, MAX_LOG_BYTES};

pub use audit::{
    ElfRequirements, audit_elf, audit_executable, elf_requirements, script_interpreter,
};
use ruix_common::{BuildOperation, Derivation, Input, Output};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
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
    #[error("build {0}")]
    TimedOut(String),
    #[error("build cancelled")]
    Cancelled,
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

/// A runtime mount whose source has been checked to stay inside its declared
/// input and to have the file type its destination requires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedMount {
    pub source: PathBuf,
    pub destination: String,
}

/// Sandbox used for helper commands that staging operations run (applet
/// enumeration). Only the named binary and these runtime mounts are visible.
pub struct OperationSandbox<'a> {
    pub bwrap: &'a Path,
    pub mounts: &'a [ValidatedMount],
}

/// Check every declared runtime mount: the source must stay inside its
/// declared input after symlink resolution, and its type must match the
/// destination's expected type.
pub fn validated_mounts(
    derivation: &Derivation,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
) -> Result<Vec<ValidatedMount>, Error> {
    let mut mounts = Vec::new();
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
        let valid = match destination.as_str() {
            "/lib64/ld-linux-x86-64.so.2"
            | "/lib/ld-musl-x86_64.so.1"
            | "/lib/libc.so"
            | "/bin/sh"
            | "/etc/resolv.conf"
            | "/etc/ssl/certs/ca-certificates.crt" => metadata.is_file(),
            "/lib/x86_64-linux-gnu" | "/tmp/sysroot" => metadata.is_dir(),
            _ => false,
        };
        if !valid {
            return Err(Error::Invalid(format!(
                "invalid runtime mount type or destination: {destination}"
            )));
        }
        mounts.push(ValidatedMount {
            source,
            destination: destination.clone(),
        });
    }
    Ok(mounts)
}

/// The parallelism offered to builds as `RUIX_BUILD_CORES`, like Nix's
/// `NIX_BUILD_CORES`: the host's `RUIX_BUILD_CORES` when it is a positive
/// integer, else the available parallelism. It is set at run time and is not
/// part of any derivation, so recipes that use it must produce the same
/// output at any value (the reproducibility gates check this).
pub fn build_cores(host_setting: Option<&str>) -> usize {
    host_setting
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// The phase environment variable that asks for [`sandbox_etc`]'s files.
pub const SANDBOX_ETC: &str = "RUIX_SANDBOX_ETC";

/// The build sandbox's /etc files: the build user (root in its user
/// namespace), its group, and localhost.
fn sandbox_etc() -> std::io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("passwd"),
        "root:x:0:0:ruix build user:/tmp:/bin/sh\nnobody:x:65534:65534:nobody:/nonexistent:/bin/false\n",
    )?;
    std::fs::write(dir.path().join("group"), "root:x:0:\nnogroup:x:65534:\n")?;
    std::fs::write(
        dir.path().join("hosts"),
        "127.0.0.1 localhost\n::1 localhost\n",
    )?;
    Ok(dir)
}

/// Bubblewrap invocation shared by every sandboxed command. Network isolation
/// is added by callers because fixed-output fetches may need the network.
fn sandbox_command(bwrap: &Path) -> Command {
    let cores = build_cores(std::env::var("RUIX_BUILD_CORES").ok().as_deref());
    let mut cmd = Command::new(bwrap);
    cmd.env_clear().stdin(Stdio::null()).args([
        "--unshare-user",
        "--unshare-pid",
        "--unshare-uts",
        "--unshare-ipc",
        "--unshare-cgroup-try",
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
        "--dev",
        "/dev",
        // A private /proc is required by tools that resolve their own binary
        // through /proc/self/exe (e.g. the seeded rustc wrapper). With
        // --unshare-pid it shows only the sandbox's processes.
        "--proc",
        "/proc",
        "--setenv",
        "SOURCE_DATE_EPOCH",
        "1",
        "--setenv",
        "RUIX_BUILD_CORES",
    ]);
    cmd.arg(cores.to_string());
    cmd
}

/// Build a symlink farm presenting declared inputs and runtime mounts at
/// their logical paths, for static audits.
fn runtime_view(
    inputs: &BTreeMap<String, PathBuf>,
    mounts: &[ValidatedMount],
) -> Result<tempfile::TempDir, Error> {
    let view = tempfile::tempdir()?;
    let entries = inputs
        .iter()
        .map(|(logical, host)| (logical.as_str(), host))
        .chain(mounts.iter().map(|m| (m.destination.as_str(), &m.source)));
    for (logical, host) in entries {
        let target = view.path().join(logical.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::os::unix::fs::symlink(host, &target)?;
    }
    Ok(view)
}

/// Audit every ELF file input against the declared runtime view.
fn audit_file_inputs(inputs: &BTreeMap<String, PathBuf>, view: &Path) -> Result<(), Error> {
    for host in inputs.values() {
        if std::fs::metadata(host)?.is_file() && elf_requirements(host)?.is_some() {
            audit_elf(host, &[view.to_path_buf()])?;
        }
    }
    Ok(())
}

fn is_label_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"+-_.".contains(&b)
}

/// Placeholder substitution for phase strings. A placeholder matches only a
/// complete label: `@input:sdk` does not rewrite the prefix of `@input:sdk2`.
struct Substitutions<'a> {
    inputs: &'a BTreeMap<String, String>,
    file_seeds: BTreeSet<String>,
    outputs: Option<&'a BTreeMap<String, String>>,
    build: Option<&'a str>,
}

impl Substitutions<'_> {
    fn label_at<'m>(
        rest: &str,
        map: &'m BTreeMap<String, String>,
    ) -> Option<(usize, &'m String, &'m str)> {
        let end = rest.bytes().take_while(|b| is_label_byte(*b)).count();
        map.get_key_value(&rest[..end])
            .map(|(k, v)| (end, v, k.as_str()))
    }

    fn apply(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let rest = &s[i..];
            if let Some(after) = rest.strip_prefix("@input:") {
                if let Some((len, path, label)) = Self::label_at(after, self.inputs) {
                    let mut consumed = "@input:".len() + len;
                    // A single-file seed referenced with the "self" component
                    // (matching the builder-path convention) resolves to the
                    // file itself: it is bound as a file at its logical path.
                    let tail = &after[len..];
                    if self.file_seeds.contains(label)
                        && tail.starts_with("/self")
                        && tail[5..].bytes().next().is_none_or(|b| !is_label_byte(b))
                    {
                        consumed += 5;
                    }
                    out.push_str(path);
                    i += consumed;
                    continue;
                }
            } else if let (Some(after), Some(outputs)) =
                (rest.strip_prefix("@output:"), self.outputs)
                && let Some((len, path, _)) = Self::label_at(after, outputs)
            {
                out.push_str(path);
                i += "@output:".len() + len;
                continue;
            } else if let (Some(after), Some(build)) = (rest.strip_prefix("@build"), self.build)
                && after.bytes().next().is_none_or(|b| !is_label_byte(b))
            {
                out.push_str(build);
                i += "@build".len();
                continue;
            }
            let ch = rest.chars().next().expect("non-empty remainder");
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
}

/// Expand a derived-environment format. `{}` placeholders consume paths in
/// order; `{N}` selects path N. The forms cannot be mixed, and every path must
/// be used. Other braces are literal.
pub fn format_derived_env(format: &str, paths: &[String]) -> Result<String, Error> {
    let mut out = String::new();
    let mut sequential = 0usize;
    let mut used = vec![false; paths.len()];
    let mut indexed = false;
    let mut rest = format;
    while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if after[digits..].starts_with('}') {
            let index = if digits == 0 {
                sequential += 1;
                sequential - 1
            } else {
                indexed = true;
                after[..digits]
                    .parse::<usize>()
                    .map_err(|_| Error::Invalid(format!("invalid placeholder in {format:?}")))?
            };
            let path = paths.get(index).ok_or_else(|| {
                Error::Invalid(format!(
                    "derived environment {format:?} has more placeholders than paths"
                ))
            })?;
            used[index] = true;
            out.push_str(path);
            rest = &after[digits + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    if sequential > 0 && indexed {
        return Err(Error::Invalid(format!(
            "derived environment {format:?} mixes {{}} and {{N}} placeholders"
        )));
    }
    if used.iter().any(|u| !u) {
        return Err(Error::Invalid(format!(
            "derived environment {format:?} does not use every declared path"
        )));
    }
    Ok(out)
}

fn input_path_string(
    labels: &BTreeMap<String, String>,
    input: &str,
    components: &[String],
) -> Result<String, Error> {
    let mut path = labels
        .get(input)
        .ok_or_else(|| Error::Invalid(format!("unknown input {input}")))?
        .clone();
    for c in components {
        path.push('/');
        path.push_str(c);
    }
    Ok(path)
}

/// Run `<binary> --list` inside a sandbox containing only the binary and the
/// derivation's runtime mounts, and return the applet names it prints.
fn list_applets(
    sandbox: &OperationSandbox<'_>,
    host: &Path,
    logical: &str,
) -> Result<Vec<String>, Error> {
    if !sandbox.bwrap.is_absolute() {
        return Err(Error::Invalid("bubblewrap path must be absolute".into()));
    }
    let mut cmd = sandbox_command(sandbox.bwrap);
    cmd.arg("--unshare-net")
        .arg("--ro-bind")
        .arg(host)
        .arg(logical);
    for mount in sandbox.mounts {
        cmd.arg("--ro-bind")
            .arg(&mount.source)
            .arg(&mount.destination);
    }
    cmd.args(["--chdir", "/", "--"])
        .arg(logical)
        .arg("--list")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn()?;
    let mut stdout = Vec::new();
    child
        .stdout
        .take()
        .expect("piped stdout")
        .take(1024 * 1024 + 1)
        .read_to_end(&mut stdout)?;
    let status = child.wait()?;
    if !status.success() {
        return Err(Error::Invalid(format!("cannot list applets: {status}")));
    }
    if stdout.len() > 1024 * 1024 {
        return Err(Error::Invalid("applet list exceeds 1 MiB".into()));
    }
    let list = String::from_utf8(stdout).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut applets = Vec::new();
    for applet in list.lines() {
        if applet.is_empty() || applet.contains('/') || applet == "." || applet == ".." {
            return Err(Error::Invalid(format!("invalid applet name {applet:?}")));
        }
        applets.push(applet.to_owned());
    }
    Ok(applets)
}

/// Apply declarative IR v4 staging operations to an isolated build tree. No
/// operation follows a symlink inside the build tree, and helper commands run
/// only inside `sandbox`.
pub fn execute_operations(
    operations: &[BuildOperation],
    inputs: &BTreeMap<String, PathBuf>,
    input_paths: &BTreeMap<String, String>,
    build_tree: &Path,
    sandbox: &OperationSandbox<'_>,
) -> Result<(), Error> {
    let subst = Substitutions {
        inputs: input_paths,
        file_seeds: BTreeSet::new(),
        outputs: None,
        build: None,
    };
    let host_input = |input: &str| {
        inputs
            .get(input)
            .ok_or_else(|| Error::Invalid(format!("missing input {input}")))
    };
    // Resolve a source inside a declared input; the input is a trusted,
    // immutable store object, so canonicalisation is a containment check.
    let input_source = |input: &str, source: &str| -> Result<PathBuf, Error> {
        let root = std::fs::canonicalize(host_input(input)?)?;
        let src = std::fs::canonicalize(root.join(source))?;
        if !src.starts_with(&root) {
            return Err(Error::Invalid(format!(
                "source {source} escapes declared input {input}"
            )));
        }
        Ok(src)
    };
    let copy_from_input = |src: &Path, path: &str, make_writable: bool| -> Result<(), Error> {
        let (parent, name) = match (src.parent(), src.file_name().and_then(|n| n.to_str())) {
            (Some(p), Some(n)) => (p, n),
            _ => return Err(Error::Invalid("unsupported copy source".into())),
        };
        let src_dir = safefs::open_root(parent)?;
        let (dst_dir, dst_name) = safefs::open_parent(build_tree, path, true)?;
        safefs::copy_at(
            &src_dir,
            name,
            &dst_dir,
            dst_name,
            safefs::CopyOptions { make_writable },
        )
    };
    for op in operations {
        match op {
            BuildOperation::Mkdir { path } => {
                safefs::open_dir(build_tree, path, true)?;
            }
            BuildOperation::Symlink { target, path } => {
                // Targets may reference declared inputs (@input:<label>[/sub])
                // which resolve to the input's logical store path, so recipes
                // can link in-tree prerequisites (e.g. GCC's gmp/mpfr/mpc).
                safefs::symlink(build_tree, path, &subst.apply(target))?;
            }
            BuildOperation::CopyTree {
                input,
                source,
                path,
                make_writable,
            } => {
                let src = input_source(input, source)?;
                copy_from_input(&src, path, *make_writable)?;
            }
            BuildOperation::CopyFile {
                input,
                source,
                path,
                mode,
            } => {
                let src = input_source(input, source)?;
                if !src.is_file() {
                    return Err(Error::Invalid(format!(
                        "copy-file source {source} is not a file"
                    )));
                }
                copy_from_input(&src, path, false)?;
                if let Some(mode) = mode {
                    safefs::set_mode(build_tree, path, *mode)?;
                }
            }
            BuildOperation::AppletSymlinks { input, path } => {
                let binary = host_input(input)?;
                let logical = input_paths
                    .get(input)
                    .ok_or_else(|| Error::Invalid(format!("missing input path {input}")))?;
                let applets = list_applets(sandbox, binary, logical)?;
                safefs::open_dir(build_tree, path, true)?;
                for applet in applets {
                    safefs::symlink(build_tree, &format!("{path}/{applet}"), logical)?;
                }
            }
            BuildOperation::ReplaceOne {
                path,
                input,
                token,
                replacement,
            } => {
                host_input(input)?;
                if safefs::kind_of(build_tree, path)? != Some(safefs::Kind::File) {
                    return Err(Error::Invalid(format!(
                        "guarded replacement target {path} is not a regular file"
                    )));
                }
                let contents = safefs::read_to_string(build_tree, path)?;
                if contents.matches(token.as_str()).count() != 1 {
                    return Err(Error::Invalid(
                        "guarded replacement expected exactly one match".into(),
                    ));
                }
                safefs::write_file(
                    build_tree,
                    path,
                    contents.replacen(token.as_str(), replacement, 1).as_bytes(),
                )?;
            }
        }
    }
    Ok(())
}

/// A build's `/tmp`, removed when the build ends. Builds (test suites
/// mostly) leave directories without permissions in it, which would stop
/// the removal halfway.
struct BuildTree(Option<tempfile::TempDir>);

impl BuildTree {
    fn path(&self) -> &Path {
        self.0
            .as_ref()
            .expect("the tree is held until it is dropped")
            .path()
    }

    fn keep(mut self) {
        if let Some(tree) = self.0.take() {
            let _ = tree.keep();
        }
    }
}

impl Drop for BuildTree {
    fn drop(&mut self) {
        let Some(tree) = self.0.take() else { return };
        if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
            return;
        }
        let path = tree.path().to_path_buf();
        make_removable(&path);
        if let Err(e) = tree.close() {
            eprintln!("ruix: cannot remove the build tree {}: {e}", path.display());
        }
    }
}

/// Give the owner access to every directory below `dir`; symbolic links are
/// not followed.
fn make_removable(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(entry.path());
            }
        }
    }
}

fn keep_or_temp() -> Result<BuildTree, Error> {
    // RUIX_KEEP_BUILD_TREE=1 leaks every build tree for post-mortem
    // debugging; `Control::keep_failed` keeps only failed ones.
    Ok(BuildTree(Some(
        if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
            tempfile::Builder::new().disable_cleanup(true).tempdir()?
        } else {
            tempfile::tempdir()?
        },
    )))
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
    run_controlled(
        derivation,
        inputs,
        labels,
        scratch_store,
        bwrap,
        &Control::default(),
    )
}

/// As [`run`], supervised by `control`: output goes to its log, and the
/// build is killed on a time limit or cancellation.
pub fn run_controlled(
    derivation: &Derivation,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    scratch_store: &Path,
    bwrap: &Path,
    control: &Control,
) -> Result<(), Error> {
    if !bwrap.is_absolute() {
        return Err(Error::Invalid("bubblewrap path must be absolute".into()));
    }
    let log = supervise::Log::open(control)?;
    if !derivation.phases.is_empty() {
        return run_phases(
            derivation,
            inputs,
            labels,
            scratch_store,
            bwrap,
            control,
            &log,
        );
    }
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
    let input = labels
        .get(&derivation.builder.input)
        .ok_or_else(|| Error::Invalid("missing builder input".into()))?;
    let builder = match derivation.inputs.get(&derivation.builder.input) {
        Some(Input::Seed { .. } | Input::SeedTree { .. }) => input.clone(),
        Some(Input::Derivation { .. }) => format!("{input}/{}", derivation.builder.path),
        None => return Err(Error::Invalid("missing builder declaration".into())),
    };
    let mounts = validated_mounts(derivation, inputs, labels)?;
    // Resolve the builder's ELF closure against a virtual view containing only
    // declared inputs and runtime mounts. This fails before entering bwrap when
    // an interpreter or DT_NEEDED library is absent from the declaration.
    let view = runtime_view(inputs, &mounts)?;
    // Audit declared input files only when this derivation declares an
    // execution context (runtime mounts). Helper derivations that merely copy
    // or assemble data (profile assembly, unpacking) never execute their
    // inputs, and the consumers of their outputs declare their own runtime
    // views. The builder binary itself is always audited.
    if !mounts.is_empty() {
        audit_file_inputs(inputs, view.path())?;
    }
    let builder_host = audit::resolve_in_view(view.path(), &builder)?.ok_or_else(|| {
        Error::Invalid(format!(
            "builder {builder} does not resolve to a file in its declared input"
        ))
    })?;
    audit_executable(&builder_host, &[view.path().to_path_buf()])?;
    let build_tree = keep_or_temp()?;
    let mut cmd = sandbox_command(bwrap);
    cmd.args(["--dir", "/ruix", "--bind"])
        .arg(scratch_store)
        .arg("/ruix/store")
        .arg("--bind")
        .arg(build_tree.path())
        .arg("/tmp")
        .args(["--chdir", "/tmp"]);
    if !derivation.network {
        cmd.arg("--unshare-net");
    }
    for (logical, host) in inputs {
        cmd.arg("--ro-bind").arg(host).arg(logical);
    }
    if !mounts.is_empty() {
        for dir in [
            "/bin",
            "/lib",
            "/lib64",
            "/etc",
            "/etc/ssl",
            "/etc/ssl/certs",
        ] {
            cmd.args(["--dir", dir]);
        }
    }
    for mount in &mounts {
        if mount.destination == "/tmp/sysroot" {
            cmd.arg("--dir").arg(&mount.destination);
        }
        cmd.arg("--ro-bind")
            .arg(&mount.source)
            .arg(&mount.destination);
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
    cmd.arg("--").arg(builder).args(&derivation.args);
    let status = supervise::run(
        &mut cmd,
        control,
        &log,
        supervise::Sink::Stderr,
        supervise::Sink::Stderr,
    )?;
    if !status.success() {
        return Err(Error::Failed(status));
    }
    Ok(())
}

/// Collect bounded diagnostics after a failed phase without following any
/// symlink the build left in its tree.
fn phase_failure_context(tree: &Path, phase: &ruix_common::BuildPhase) -> String {
    let mut text = String::new();
    for name in [
        format!("{}.stderr", phase.name),
        format!("{}.stdout", phase.name),
        "configure.stderr".into(),
        "configure.stdout".into(),
    ] {
        if let Ok(log) = safefs::read_tail(tree, &name, 64 * 1024) {
            let tail: Vec<&str> = log.lines().rev().take(20).collect();
            text.push_str(&format!(
                "\n--- {name} tail ---\n{}",
                tail.into_iter().rev().collect::<Vec<_>>().join("\n")
            ));
        }
    }
    let cwd = phase
        .working_directory
        .as_deref()
        .and_then(|cwd| cwd.strip_prefix("@build/"));
    let mut config_logs = Vec::new();
    if let Some(rel) = cwd {
        config_logs.push(format!("{rel}/config.log"));
    }
    config_logs.push("config.log".into());
    for candidate in config_logs {
        if let Ok(log) = safefs::read_tail(tree, &candidate, 64 * 1024) {
            let tail: Vec<&str> = log.lines().rev().take(30).collect();
            text.push_str(&format!(
                "\n--- {candidate} tail ---\n{}",
                tail.into_iter().rev().collect::<Vec<_>>().join("\n")
            ));
            break;
        }
    }
    if text.is_empty() {
        // Nothing recognizable: list the phase cwd so the failure is at least
        // locatable.
        let listing = |rel: Option<&str>| {
            safefs::list_dir(tree, rel).map(|entries| {
                entries
                    .into_iter()
                    .take(50)
                    .map(|(name, kind)| {
                        if kind == safefs::Kind::Dir {
                            format!("{name}/")
                        } else {
                            name
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        };
        if let Some(rel) = cwd
            && let Ok(names) = listing(Some(rel))
        {
            text.push_str(&format!("\ncwd listing: {names}"));
        }
        if let Ok(names) = listing(None) {
            text.push_str(&format!("\n/tmp listing: {names}"));
        }
    }
    text
}

fn run_phases(
    d: &Derivation,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    scratch: &Path,
    bwrap: &Path,
    control: &Control,
    log: &supervise::Log,
) -> Result<(), Error> {
    let mounts = validated_mounts(d, inputs, labels)?;
    let view = runtime_view(inputs, &mounts)?;
    audit_file_inputs(inputs, view.path())?;
    // Phase derivations stage and build inside their own build tree.
    let tree = keep_or_temp()?;
    let mut op_inputs = BTreeMap::new();
    let mut op_paths = BTreeMap::new();
    for (label, logical) in labels {
        if let Some(host) = inputs.get(logical) {
            op_inputs.insert(label.clone(), host.clone());
            op_paths.insert(label.clone(), logical.clone());
        }
    }
    let mut outputs = BTreeMap::new();
    let mut output_logical = BTreeMap::new();
    for name in d.outputs.keys() {
        let logical = d
            .output_path(name)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let base = logical
            .rsplit('/')
            .next()
            .ok_or_else(|| Error::Invalid("invalid output path".into()))?;
        let host = scratch.join(base);
        std::fs::create_dir_all(&host)?;
        outputs.insert(name.clone(), host);
        output_logical.insert(name.clone(), logical);
    }
    let subst = Substitutions {
        inputs: labels,
        file_seeds: d
            .inputs
            .iter()
            .filter(|(_, i)| matches!(i, Input::Seed { .. }))
            .map(|(k, _)| k.clone())
            .collect(),
        outputs: Some(&output_logical),
        build: Some("/tmp"),
    };
    let sandbox = OperationSandbox {
        bwrap,
        mounts: &mounts,
    };
    for phase in &d.phases {
        let fail = |e: Error| Error::Invalid(format!("phase {}: {e}", phase.name));
        execute_operations(
            &phase.operations,
            &op_inputs,
            &op_paths,
            tree.path(),
            &sandbox,
        )
        .map_err(fail)?;
        for f in &phase.generated_files {
            let content = if f.content_parts.is_empty() {
                f.contents.clone()
            } else {
                let mut s = String::new();
                for p in &f.content_parts {
                    match p {
                        ruix_common::GeneratedFilePart::Literal { text } => s.push_str(text),
                        ruix_common::GeneratedFilePart::InputPath { input, components } => {
                            s.push_str(&input_path_string(labels, input, components)?)
                        }
                    }
                }
                s
            };
            safefs::write_file(tree.path(), &f.path, content.as_bytes()).map_err(fail)?;
        }
        let phase_inputs: BTreeSet<&str> = phase.inputs.iter().map(String::as_str).collect();
        let phase_outputs: BTreeSet<&str> = phase.outputs.iter().map(String::as_str).collect();
        let mut env = d.env.clone();
        env.extend(phase.env.clone());
        for e in &phase.derived_env {
            let paths = e
                .input_paths
                .iter()
                .map(|p| input_path_string(labels, &p.input, &p.components))
                .collect::<Result<Vec<_>, _>>()?;
            env.insert(
                e.key.clone(),
                format_derived_env(&e.format, &paths).map_err(fail)?,
            );
        }
        let stdout = safefs::create_file(tree.path(), &format!("{}.stdout", phase.name), 0o644)
            .map_err(fail)?;
        let stderr = safefs::create_file(tree.path(), &format!("{}.stderr", phase.name), 0o644)
            .map_err(fail)?;
        let mut cmd = sandbox_command(bwrap);
        cmd.args(["--unshare-net", "--dir", "/ruix/store", "--bind"])
            .arg(tree.path())
            .arg("/tmp");
        // Only the phase's declared inputs are visible, with the run-time
        // closure of the derivation's inputs (unlabelled inputs). Runtime
        // mounts bind their validated sources independently of the input list.
        let labelled: BTreeSet<&String> = labels.values().collect();
        for (logical, host) in inputs {
            if !labelled.contains(logical) {
                cmd.arg("--ro-bind").arg(host).arg(logical);
            }
        }
        for label in &phase.inputs {
            let logical = labels
                .get(label)
                .ok_or_else(|| Error::Invalid(format!("phase input {label} has no label")))?;
            let host = inputs
                .get(logical)
                .ok_or_else(|| Error::Invalid(format!("phase input {label} is missing")))?;
            cmd.arg("--ro-bind").arg(host).arg(logical);
        }
        for mount in &mounts {
            cmd.arg("--ro-bind")
                .arg(&mount.source)
                .arg(&mount.destination);
        }
        // Derivations that declare RUIX_SANDBOX_ETC=1 get a minimal
        // /etc/passwd, /etc/group and /etc/hosts, as Guix's and Nix's
        // builds do, for test suites that look up the build user or
        // resolve localhost. It is opt-in so the recorded bootstrap's
        // outputs stay unchanged.
        let _etc = if env.get(SANDBOX_ETC).map(String::as_str) == Some("1") {
            let etc = sandbox_etc()?;
            for name in ["passwd", "group", "hosts"] {
                cmd.arg("--ro-bind")
                    .arg(etc.path().join(name))
                    .arg(format!("/etc/{name}"));
            }
            Some(etc)
        } else {
            None
        };
        // Declared phase outputs are writable; the others stay read-only.
        for (name, host) in &outputs {
            let flag = if phase_outputs.contains(name.as_str()) {
                "--bind"
            } else {
                "--ro-bind"
            };
            cmd.arg(flag).arg(host).arg(&output_logical[name]);
        }
        cmd.arg("--chdir").arg(
            phase
                .working_directory
                .as_deref()
                .map(|w| subst.apply(w))
                .unwrap_or_else(|| "/tmp".into()),
        );
        for (k, v) in env {
            cmd.arg("--setenv").arg(k).arg(subst.apply(&v));
        }
        for (label, logical) in labels {
            if phase_inputs.contains(label.as_str()) {
                cmd.arg("--setenv")
                    .arg(label_env("INPUT", label))
                    .arg(logical);
            }
        }
        for (name, logical) in &output_logical {
            cmd.arg("--setenv")
                .arg(label_env("OUTPUT", name))
                .arg(logical);
        }
        cmd.arg("--")
            .args(phase.argv.iter().map(|s| subst.apply(s)));
        log.note(&format!("phase {}", phase.name));
        let status = supervise::run(
            &mut cmd,
            control,
            log,
            supervise::Sink::File(stdout),
            supervise::Sink::File(stderr),
        );
        let failure = match status {
            Ok(status) if status.success() => None,
            Ok(status) => Some(format!("phase {} failed with {status}", phase.name)),
            Err(e @ (Error::TimedOut(_) | Error::Cancelled)) => {
                Some(format!("phase {}: {e}", phase.name))
            }
            Err(e) => return Err(fail(e)),
        };
        if let Some(failure) = failure {
            let context = phase_failure_context(tree.path(), phase);
            let kept = if control.keep_failed {
                let path = tree.path().to_path_buf();
                tree.keep();
                format!("; build tree kept: {}", path.display())
            } else {
                String::new()
            };
            return Err(Error::Invalid(format!("{failure}{kept}{context}")));
        }
        for install in &phase.installs {
            if !phase_outputs.contains(install.output.as_str()) {
                return Err(fail(Error::Invalid(format!(
                    "install targets output {} not declared by the phase",
                    install.output
                ))));
            }
            let out = outputs
                .get(&install.output)
                .ok_or_else(|| Error::Invalid(format!("phase {} unknown output", phase.name)))?;
            for (src, dst) in install.sources.iter().zip(&install.destinations) {
                // A top-level source symlink is resolved inside the build
                // tree's sandbox view; nested symlinks are copied verbatim.
                let resolved = safefs::resolve_in_tree(tree.path(), src, "/tmp").map_err(fail)?;
                let (src_dir, src_name) = safefs::open_parent(tree.path(), &resolved, false)?;
                let (dst_dir, dst_name) = safefs::open_parent(out, dst, true).map_err(fail)?;
                safefs::copy_at(
                    &src_dir,
                    src_name,
                    &dst_dir,
                    dst_name,
                    safefs::CopyOptions {
                        make_writable: false,
                    },
                )
                .map_err(fail)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// Directories searched for a host executable's shared libraries, after
/// its own search paths.
const HOST_LIBRARY_DIRS: &[&str] = &[
    "/lib/x86_64-linux-gnu",
    "/usr/lib/x86_64-linux-gnu",
    "/lib64",
    "/usr/lib64",
    "/lib",
    "/usr/lib",
];

/// The host files `exe` needs to run: itself, its ELF interpreter and the
/// shared libraries it loads, transitively. A static executable needs only
/// itself.
pub fn host_runtime_closure(exe: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut files = vec![std::fs::canonicalize(exe)?];
    let mut seen = BTreeSet::new();
    let mut pending = vec![files[0].clone()];
    while let Some(file) = pending.pop() {
        let Some(req) = elf_requirements(&file)? else {
            continue;
        };
        if let Some(interp) = req.interpreter {
            let path = PathBuf::from(&interp);
            if seen.insert(path.clone()) {
                files.push(path);
            }
        }
        for lib in req.needed {
            let found = req
                .search_paths
                .iter()
                .map(String::as_str)
                .chain(HOST_LIBRARY_DIRS.iter().copied())
                .map(|dir| Path::new(dir).join(&lib))
                .find(|p| p.is_file())
                .ok_or_else(|| {
                    Error::Invalid(format!("{}: library {lib} not found", file.display()))
                })?;
            if seen.insert(found.clone()) {
                // Bubblewrap creates separate directories even when the host
                // aliases /lib64 and /usr/lib. Preserve the loader's other
                // default paths for this same file, keeping its SONAME.
                let target = std::fs::canonicalize(&found)?;
                files.push(found.clone());
                if HOST_LIBRARY_DIRS
                    .iter()
                    .any(|dir| found == Path::new(dir).join(&lib))
                {
                    for dir in HOST_LIBRARY_DIRS {
                        let alias = Path::new(dir).join(&lib);
                        if !seen.contains(&alias)
                            && std::fs::canonicalize(&alias).is_ok_and(|p| p == target)
                        {
                            seen.insert(alias.clone());
                            files.push(alias);
                        }
                    }
                }
                pending.push(target);
            }
        }
    }
    Ok(files)
}

/// Run the host executable `exe` (with `args`) in a sandbox with no
/// network and nothing of the host but `exe`'s runtime closure, the
/// read-only `inputs` and the writable `output` (host path, path inside).
/// Used for work the orchestrator would otherwise do itself on untrusted
/// bytes, such as unpacking archives.
pub fn run_tool_sandboxed(
    bwrap: &Path,
    exe: &Path,
    args: &[std::ffi::OsString],
    inputs: &[(PathBuf, String)],
    output: (&Path, &str),
) -> Result<(), Error> {
    if !bwrap.is_absolute() {
        return Err(Error::Invalid("bubblewrap path must be absolute".into()));
    }
    let closure = host_runtime_closure(exe)?;
    let mut cmd = sandbox_command(bwrap);
    cmd.arg("--unshare-net");
    for file in &closure {
        cmd.arg("--ro-bind").arg(file).arg(file);
    }
    // The executable itself under a fixed name.
    cmd.arg("--ro-bind").arg(&closure[0]).arg("/tool");
    for (host, inside) in inputs {
        cmd.arg("--ro-bind").arg(host).arg(inside);
    }
    cmd.arg("--bind").arg(output.0).arg(output.1);
    cmd.args(["--chdir", "/", "--", "/tool"]).args(args);
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    let out = cmd.output()?;
    if !out.status.success() {
        let tail = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Invalid(format!(
            "sandboxed {} failed ({}): {}",
            exe.display(),
            out.status,
            tail.trim()
        )));
    }
    Ok(())
}

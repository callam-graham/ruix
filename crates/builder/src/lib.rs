//! Execute a derivation with only its declared inputs in Linux namespaces.
use ruix_common::{BuildOperation, Derivation, Input, Output};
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

/// Apply declarative IR v4 staging operations to an isolated build tree.
pub fn execute_operations(
    operations: &[BuildOperation],
    inputs: &BTreeMap<String, PathBuf>,
    input_paths: &BTreeMap<String, String>,
    build_tree: &Path,
) -> Result<(), Error> {
    use std::os::unix::fs::symlink;
    for op in operations {
        let relative = match op {
            BuildOperation::Mkdir { path }
            | BuildOperation::CopyTree { path, .. }
            | BuildOperation::CopyFile { path, .. }
            | BuildOperation::Symlink { path, .. }
            | BuildOperation::AppletSymlinks { path, .. }
            | BuildOperation::ReplaceOne { path, .. } => path,
        };
        let destination = safe_build_path(build_tree, relative)?;
        match op {
            BuildOperation::Mkdir { .. } => std::fs::create_dir_all(destination)?,
            BuildOperation::Symlink { target, .. } => {
                // Targets may reference declared inputs (@input:<label>[/sub])
                // which resolve to the input's logical store path, so recipes
                // can link in-tree prerequisites (e.g. GCC's gmp/mpfr/mpc).
                let mut resolved = target.clone();
                for (k, path) in input_paths {
                    resolved = resolved.replace(&format!("@input:{k}"), path);
                }
                if let Some(p) = destination.parent() {
                    std::fs::create_dir_all(p)?;
                }
                symlink(&resolved, &destination)?;
            }
            BuildOperation::CopyTree {
                input,
                source,
                path: _,
                make_writable,
            } => {
                let root = inputs
                    .get(input)
                    .ok_or_else(|| Error::Invalid(format!("missing input {input}")))?;
                let root = std::fs::canonicalize(root)?;
                let src = std::fs::canonicalize(root.join(source))?;
                if !src.starts_with(&root) {
                    return Err(Error::Invalid(
                        "copy-tree source escapes declared input".into(),
                    ));
                }
                if let Some(p) = destination.parent() {
                    std::fs::create_dir_all(p)?;
                }
                copy_tree(&src, &destination)?;
                if *make_writable {
                    make_tree_writable(&destination)?;
                }
            }
            BuildOperation::CopyFile {
                input,
                source,
                mode,
                ..
            } => {
                let root = std::fs::canonicalize(
                    inputs
                        .get(input)
                        .ok_or_else(|| Error::Invalid(format!("missing input {input}")))?,
                )?;
                let src = std::fs::canonicalize(root.join(source))?;
                if !src.starts_with(&root) || !src.is_file() {
                    return Err(Error::Invalid(
                        "copy-file source escapes input or is not a file".into(),
                    ));
                }
                if let Some(p) = destination.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::copy(src, &destination)?;
                if let Some(mode) = mode {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(destination, std::fs::Permissions::from_mode(*mode))?;
                }
            }
            BuildOperation::AppletSymlinks { input, .. } => {
                let binary = inputs
                    .get(input)
                    .ok_or_else(|| Error::Invalid(format!("missing input {input}")))?;
                std::fs::create_dir_all(&destination)?;
                let output = Command::new(binary).env_clear().arg("--list").output()?;
                if !output.status.success() {
                    return Err(Error::Invalid("cannot list applets".into()));
                }
                let list =
                    String::from_utf8(output.stdout).map_err(|e| Error::Invalid(e.to_string()))?;
                for applet in list.lines() {
                    if applet.is_empty() || applet.contains('/') || applet == "." || applet == ".."
                    {
                        return Err(Error::Invalid("invalid applet name".into()));
                    }
                    let target = input_paths
                        .get(input)
                        .ok_or_else(|| Error::Invalid(format!("missing input path {input}")))?;
                    symlink(target, destination.join(applet))?;
                }
            }
            BuildOperation::ReplaceOne {
                path: _,
                input,
                token,
                replacement,
            } => {
                let _ = inputs
                    .get(input)
                    .ok_or_else(|| Error::Invalid(format!("missing input {input}")))?;
                if std::fs::symlink_metadata(&destination)?
                    .file_type()
                    .is_symlink()
                {
                    return Err(Error::Invalid(
                        "guarded replacement target is a symlink".into(),
                    ));
                }
                let contents = std::fs::read_to_string(&destination)?;
                if contents.matches(token).count() != 1 {
                    return Err(Error::Invalid(
                        "guarded replacement expected exactly one match".into(),
                    ));
                }
                std::fs::write(destination, contents.replacen(token, replacement, 1))?;
            }
        }
    }
    Ok(())
}

fn safe_build_path(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    let root = std::fs::canonicalize(root)?;
    let candidate = root.join(relative);
    let mut current = root.clone();
    if let Some(parent) = Path::new(relative).parent() {
        for component in parent.components() {
            current.push(component);
            match std::fs::symlink_metadata(&current) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(Error::Invalid(format!(
                        "build operation traverses symlink: {relative}"
                    )));
                }
                Ok(meta) if !meta.is_dir() => {
                    return Err(Error::Invalid(format!(
                        "build operation parent is not a directory: {relative}"
                    )));
                }
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
    }
    if !candidate.starts_with(&root) {
        return Err(Error::Invalid("build operation escapes build tree".into()));
    }
    Ok(candidate)
}
fn copy_tree(src: &Path, dst: &Path) -> Result<(), Error> {
    let meta = std::fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(src)?, dst)?;
    } else if meta.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)?;
        // Preserve the source mtime: fs::copy stamps every file with "now",
        // so a source tree whose generated files sort before their generators
        // (e.g. arparse.c vs arparse.y) would look stale and make would
        // regenerate them with tools the sandbox may not carry (bison, perl).
        if let Ok(src_meta) = std::fs::metadata(src) {
            if let Ok(modified) = src_meta.modified() {
                use std::os::unix::fs::PermissionsExt;
                let dst_meta = std::fs::symlink_metadata(dst)?;
                let original_mode = dst_meta.permissions().mode();
                let writable = std::fs::Permissions::from_mode((original_mode & !0o222) | 0o200);
                std::fs::set_permissions(dst, writable)?;
                if let Ok(f) = std::fs::File::options().write(true).open(dst) {
                    if f.set_times(std::fs::FileTimes::new().set_modified(modified))
                        .is_ok()
                    {
                        let restore = std::fs::Permissions::from_mode(original_mode);
                        std::fs::set_permissions(dst, restore)?;
                    }
                }
            }
        }
    }
    Ok(())
}
fn make_tree_writable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_symlink() {
        let mut perms = meta.permissions();
        perms.set_mode(perms.mode() | 0o200);
        std::fs::set_permissions(path, perms)?;
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            make_tree_writable(&entry?.path())?;
        }
    }
    Ok(())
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
    if !derivation.phases.is_empty() {
        return run_phases(derivation, inputs, labels, scratch_store, bwrap);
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
    // RUIX_KEEP_BUILD_TREE=1 leaks the build tree for post-mortem debugging
    // of failed phase runs; scratch entries idle for 24h are pruned anyway.
    let build_tree = if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
        tempfile::Builder::new().disable_cleanup(true).tempdir()?
    } else {
        tempfile::tempdir()?
    };
    let mut operation_inputs = BTreeMap::new();
    let mut operation_paths = BTreeMap::new();
    for (label, logical) in labels {
        if let Some(host) = inputs.get(logical) {
            operation_inputs.insert(label.clone(), host.clone());
            operation_paths.insert(label.clone(), logical.clone());
        }
    }
    for phase in &derivation.phases {
        execute_operations(
            &phase.operations,
            &operation_inputs,
            &operation_paths,
            build_tree.path(),
        )?;
    }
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
    // Audit declared input files only when this derivation declares an
    // execution context (phases or runtime mounts). Helper derivations that
    // merely copy or assemble data (profile assembly, unpacking) never
    // execute their inputs, and the consumers of their outputs declare their
    // own runtime views. The builder binary itself is always audited.
    if !derivation.phases.is_empty() || !derivation.mounts.is_empty() {
        for host in inputs.values() {
            if std::fs::metadata(host)?.is_file() && elf_requirements(host)?.is_some() {
                audit_elf(host, &[runtime_view.path().to_path_buf()])?;
            }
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
        .args(["--bind"])
        .arg(build_tree.path())
        .arg("/tmp")
        .args([
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--proc",
            "/proc",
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
            | "/lib/libc.so"
            | "/bin/sh"
            | "/etc/resolv.conf"
            | "/etc/ssl/certs/ca-certificates.crt"
                if metadata.is_file() =>
            {
                ()
            }
            "/lib/x86_64-linux-gnu" | "/tmp/sysroot" if metadata.is_dir() => (),
            _ => {
                return Err(Error::Invalid(format!(
                    "invalid runtime mount type or destination: {destination}"
                )));
            }
        }
        if destination == "/tmp/sysroot" {
            cmd.arg("--dir").arg(destination);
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

fn run_phases(
    d: &Derivation,
    inputs: &BTreeMap<String, PathBuf>,
    labels: &BTreeMap<String, String>,
    scratch: &Path,
    bwrap: &Path,
) -> Result<(), Error> {
    if !bwrap.is_absolute() {
        return Err(Error::Invalid("bubblewrap path must be absolute".into()));
    }
    // Phase derivations stage and build inside their own build tree; leak it
    // when RUIX_KEEP_BUILD_TREE=1 for post-mortem debugging.
    let build_tree = if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
        tempfile::Builder::new().disable_cleanup(true).tempdir()?
    } else {
        tempfile::tempdir()?
    };
    let tree = if std::env::var_os("RUIX_KEEP_BUILD_TREE").is_some() {
        tempfile::Builder::new().disable_cleanup(true).tempdir()?
    } else {
        tempfile::tempdir()?
    };
    let mut op_inputs = BTreeMap::new();
    let mut op_paths = BTreeMap::new();
    for (label, logical) in labels {
        if let Some(host) = inputs.get(logical) {
            op_inputs.insert(label.clone(), host.clone());
            op_paths.insert(label.clone(), logical.clone());
        }
    }
    let outputs: BTreeMap<_, _> = d
        .outputs
        .keys()
        .map(|n| {
            Ok((
                n.clone(),
                scratch.join(
                    d.output_path(n)
                        .map_err(|e| Error::Invalid(e.to_string()))?
                        .rsplit('/')
                        .next()
                        .unwrap(),
                ),
            ))
        })
        .collect::<std::result::Result<_, Error>>()?;
    let output_logical: BTreeMap<_, _> = d
        .outputs
        .keys()
        .map(|n| {
            Ok((
                n.clone(),
                d.output_path(n)
                    .map_err(|e| Error::Invalid(e.to_string()))?,
            ))
        })
        .collect::<std::result::Result<_, Error>>()?;
    for out in outputs.values() {
        std::fs::create_dir_all(out)?;
    }
    for phase in &d.phases {
        if std::env::var_os("RUIX_DEBUG_REPLACE").is_some() {
            eprintln!("run_phases: entering phase {}", phase.name);
        }
        let fail = |e: Error| Error::Invalid(format!("phase {}: {e}", phase.name));
        execute_operations(&phase.operations, &op_inputs, &op_paths, tree.path()).map_err(fail)?;
        for f in &phase.generated_files {
            let dest = safe_build_path(tree.path(), &f.path)?;
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            let content = if f.content_parts.is_empty() {
                f.contents.clone()
            } else {
                let mut s = String::new();
                for p in &f.content_parts {
                    match p {
                        ruix_common::GeneratedFilePart::Literal { text } => s.push_str(text),
                        ruix_common::GeneratedFilePart::InputPath { input, components } => {
                            let mut v = labels
                                .get(input)
                                .ok_or_else(|| Error::Invalid(format!("unknown input {input}")))?
                                .clone();
                            for c in components {
                                v.push('/');
                                v.push_str(c);
                            }
                            s.push_str(&v);
                        }
                    }
                }
                s
            };
            std::fs::write(dest, content).map_err(|e| fail(e.into()))?;
        }
        for e in &phase.derived_env {
            let mut value = e.format.clone();
            for (i, p) in e.input_paths.iter().enumerate() {
                let base = labels
                    .get(&p.input)
                    .ok_or_else(|| Error::Invalid(format!("unknown input {}", p.input)))?;
                let path = p.components.iter().fold(base.clone(), |mut a, b| {
                    a.push('/');
                    a.push_str(b);
                    a
                });
                value = value.replace(&format!("{{{i}}}"), &path);
            }
        }
        let file_seed_labels: std::collections::BTreeSet<String> = d
            .inputs
            .iter()
            .filter(|(_, i)| matches!(i, ruix_common::Input::Seed { .. }))
            .map(|(k, _)| k.clone())
            .collect();
        let replace = |s: &str| {
            let mut v = s.to_string();
            if std::env::var_os("RUIX_DEBUG_REPLACE").is_some() && v.contains("@input:") {
                eprintln!("replace: {v} over {} labels", labels.len());
            }
            for (k, path) in labels {
                // A single-file seed referenced with the "self" component
                // (matching the builder-path convention) resolves to the file
                // itself: the seed is bound as a file at the logical path, so
                // /self is not a real child of the mount.
                if file_seed_labels.contains(k) {
                    v = v.replace(&format!("@input:{k}/self"), path);
                }
                v = v.replace(&format!("@input:{k}/"), &format!("{path}/"));
                v = v.replace(&format!("@input:{k}"), path);
            }
            for (k, path) in &output_logical {
                v = v.replace(&format!("@output:{k}"), path);
            }
            v.replace("@build", "/tmp")
        };
        let mut cmd = Command::new(bwrap);
        cmd.env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::from(std::fs::File::create(
                tree.path().join(format!("{}.stdout", phase.name)),
            )?))
            .stderr(Stdio::from(std::fs::File::create(
                tree.path().join(format!("{}.stderr", phase.name)),
            )?));
        cmd.args([
            "--unshare-user",
            "--unshare-pid",
            "--unshare-uts",
            "--unshare-ipc",
            "--unshare-net",
            "--uid",
            "0",
            "--gid",
            "0",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--dir",
            "/ruix",
            "--bind",
        ])
        .arg(scratch)
        .arg("/ruix/store")
        .args(["--bind"])
        .arg(tree.path())
        .arg("/tmp")
        .args([
            "--dev",
            "/dev",
            // A private /proc is required by tools that resolve their own
            // binary through /proc/self/exe (e.g. the seeded rustc wrapper).
            // With --unshare-pid it shows only the sandbox's processes.
            "--proc",
            "/proc",
            "--setenv",
            "SOURCE_DATE_EPOCH",
            "1",
        ]);
        for (logical, host) in inputs {
            cmd.arg("--ro-bind").arg(host).arg(logical);
        }
        // Runtime mounts (declared loaders, tools) bind read-only at their
        // destinations so dynamically linked binaries can execute.
        for (destination, mount) in &d.mounts {
            let logical = labels
                .get(&mount.input)
                .ok_or_else(|| Error::Invalid("runtime mount missing input label".into()))?;
            let host = inputs
                .get(logical)
                .ok_or_else(|| Error::Invalid("runtime mount missing input".into()))?;
            let source = if mount.path == "self" {
                host.clone()
            } else {
                host.join(&mount.path)
            };
            cmd.arg("--ro-bind").arg(source).arg(destination);
        }
        for o in &phase.outputs {
            let host = outputs.get(o).ok_or_else(|| {
                Error::Invalid(format!("phase {} unknown output {o}", phase.name))
            })?;
            let logical = &output_logical[o];
            cmd.arg("--bind").arg(host).arg(logical);
        }
        cmd.arg("--chdir").arg(
            phase
                .working_directory
                .as_deref()
                .map(replace)
                .unwrap_or_else(|| "/tmp".into()),
        );
        let mut env = d.env.clone();
        env.extend(phase.env.clone());
        for e in &phase.derived_env {
            let mut value = e.format.clone();
            for (i, p) in e.input_paths.iter().enumerate() {
                let mut path = labels
                    .get(&p.input)
                    .ok_or_else(|| Error::Invalid("derived env input missing".into()))?
                    .clone();
                for c in &p.components {
                    path.push('/');
                    path.push_str(c);
                }
                value = value.replace(&format!("{{{i}}}"), &path);
            }
            env.insert(e.key.clone(), value);
        }
        for (k, v) in env {
            cmd.arg("--setenv").arg(k).arg(replace(&v));
        }
        for (k, path) in labels {
            cmd.arg("--setenv").arg(label_env("INPUT", k)).arg(path);
        }
        if std::env::var_os("RUIX_DEBUG_REPLACE").is_some() {
            eprintln!("bwrap args: {:?}", cmd.get_args().collect::<Vec<_>>());
        }
        let status = cmd
            .arg("--")
            .arg(replace(&phase.argv[0]))
            .args(phase.argv.iter().skip(1).map(|s| replace(s)))
            .status()
            .map_err(|e| {
                eprintln!("bwrap spawn failed for phase {}: {e}", phase.name);
                fail(e.into())
            })?;
        if !status.success() {
            // Surface the tail of any config.log the phase left behind so
            // failures are diagnosable without reproducing the sandbox. The
            // phase cwd inside the sandbox maps into the build tree.
            let mut log_tail = String::new();
            // The sandbox /tmp maps to this tree; the phase cwd maps inside it.
            let mut log_candidates: Vec<std::path::PathBuf> = Vec::new();
            if let Some(cwd) = &phase.working_directory {
                let rel = cwd.trim_start_matches("@build/");
                log_candidates.push(tree.path().join(rel).join("config.log"));
            }
            log_candidates.push(tree.path().join("config.log"));
            let phase_logs: Vec<String> = vec![
                format!("{}.stderr", phase.name),
                format!("{}.stdout", phase.name),
                "configure.stderr".into(),
                "configure.stdout".into(),
            ];
            for name in phase_logs {
                {
                    let candidate = tree.path().join(&name);
                    if let Ok(log) = std::fs::read_to_string(&candidate) {
                        let tail: Vec<&str> = log.lines().rev().take(20).collect();
                        log_tail.push_str(&format!(
                            "\n--- {} tail ---\n{}",
                            name,
                            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                        ));
                    }
                }
            }
            for candidate in &log_candidates {
                if let Ok(log) = std::fs::read_to_string(candidate) {
                    let tail: Vec<&str> = log.lines().rev().take(30).collect();
                    let tail_text = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
                    log_tail.push_str(&format!(
                        "\n--- {} tail ---\n{}",
                        candidate.file_name().unwrap_or_default().to_string_lossy(),
                        tail_text
                    ));
                    break;
                }
            }
            if log_tail.is_empty() {
                // Nothing recognizable: list the phase cwd so the failure is
                // at least locatable.
                if let Some(cwd) = &phase.working_directory {
                    let rel = cwd.trim_start_matches("@build/");
                    if let Ok(entries) = std::fs::read_dir(tree.path().join(rel)) {
                        let names: Vec<String> = entries
                            .flatten()
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect();
                        log_tail = format!(
                            "cwd listing ({} entries): {}",
                            names.len(),
                            names.join(", ")
                        );
                    }
                    if let Ok(entries) = std::fs::read_dir(tree.path()) {
                        let names: Vec<String> = entries
                            .flatten()
                            .map(|e| {
                                let name = e.file_name().to_string_lossy().into_owned();
                                let kind = if e.path().is_dir() { "/" } else { "" };
                                format!("{name}{kind}")
                            })
                            .collect();
                        log_tail.push_str(&format!("\n/tmp listing: {}", names.join(", ")));
                    }
                    if let Ok(entries) = std::fs::read_dir(tree.path().join("source")) {
                        let names: Vec<String> = entries
                            .flatten()
                            .take(20)
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect();
                        log_tail.push_str(&format!("\n/tmp/source listing: {}", names.join(", ")));
                    } else {
                        log_tail.push_str("\n/tmp/source: MISSING");
                    }
                }
            }
            return Err(Error::Invalid(format!(
                "phase {} failed with {status}; logs: {}{}",
                phase.name,
                tree.path().display(),
                if log_tail.is_empty() {
                    String::new()
                } else {
                    format!("\n--- config.log tail ---\n{log_tail}")
                }
            )));
        }
        for install in &phase.installs {
            let out = outputs
                .get(&install.output)
                .ok_or_else(|| Error::Invalid(format!("phase {} unknown output", phase.name)))?;
            for (src, dst) in install.sources.iter().zip(&install.destinations) {
                let from = safe_build_path(tree.path(), src)?;
                let to = out.join(dst);
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p)?;
                }
                if from.is_dir() {
                    copy_tree(&from, &to)?;
                } else {
                    std::fs::copy(from, to)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruix_common::{BuilderRef, Output};
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn staging_operations_copy_writable_symlink_and_guarded_rewrite() {
        use ruix_common::BuildOperation as Op;
        let tmp = tempfile::tempdir().unwrap();
        let input = tmp.path().join("input");
        let build = tmp.path().join("build");
        fs::create_dir_all(&input).unwrap();
        fs::create_dir_all(&build).unwrap();
        fs::write(input.join("Makefile"), "x /bin/pwd y").unwrap();
        let mut inputs = BTreeMap::new();
        inputs.insert("src".into(), input.clone());
        execute_operations(
            &[
                Op::Mkdir {
                    path: "tools".into(),
                },
                Op::CopyTree {
                    input: "src".into(),
                    source: "Makefile".into(),
                    path: "source/Makefile".into(),
                    make_writable: true,
                },
                Op::ReplaceOne {
                    input: "src".into(),
                    path: "source/Makefile".into(),
                    token: "/bin/pwd".into(),
                    replacement: "pwd".into(),
                },
                Op::Symlink {
                    target: "../source".into(),
                    path: "tools/source".into(),
                },
            ],
            &inputs,
            &BTreeMap::from([("src".to_string(), "/ruix/store/source".to_string())]),
            &build,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(build.join("source/Makefile")).unwrap(),
            "x pwd y"
        );
        assert!(
            fs::symlink_metadata(build.join("tools/source"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn guarded_rewrite_fails_without_exactly_one_match() {
        use ruix_common::BuildOperation::ReplaceOne;
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("src");
        let build = tmp.path().join("build");
        fs::create_dir_all(&build).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("Makefile"), "/bin/pwd /bin/pwd").unwrap();
        let mut inputs = BTreeMap::new();
        inputs.insert("src".into(), source);
        let err = execute_operations(
            &[ReplaceOne {
                input: "src".into(),
                path: "Makefile".into(),
                token: "/bin/pwd".into(),
                replacement: "pwd".into(),
            }],
            &inputs,
            &BTreeMap::from([("src".to_string(), "/ruix/store/source".to_string())]),
            &build,
        )
        .unwrap_err();
        assert!(err.to_string().contains("exactly one"));
    }

    #[test]
    fn applet_enumeration_uses_only_the_declared_binary() {
        use ruix_common::BuildOperation::AppletSymlinks;
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let binary = tmp.path().join("busybox");
        let build = tmp.path().join("build");
        fs::create_dir_all(&build).unwrap();
        fs::write(&binary, "#!/bin/sh\nprintf 'cp\\nchmod\\n'\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        let mut inputs = BTreeMap::new();
        inputs.insert("busybox".into(), binary.clone());
        let paths = BTreeMap::from([("busybox".into(), "/ruix/store/busybox".into())]);
        execute_operations(
            &[AppletSymlinks {
                input: "busybox".into(),
                path: "tools".into(),
            }],
            &inputs,
            &paths,
            &build,
        )
        .unwrap();
        assert_eq!(
            fs::read_link(build.join("tools/cp")).unwrap(),
            PathBuf::from("/ruix/store/busybox")
        );
        assert_eq!(
            fs::read_link(build.join("tools/chmod")).unwrap(),
            PathBuf::from("/ruix/store/busybox")
        );
    }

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

//! Generation/profile activation facade. Store objects remain immutable; only
//! the profile symlink is switched, and current-system resolves through it.
//!
//! # Managed files
//!
//! Static file paths are absolute root-filesystem paths: a manifest file
//! `/etc/hosts` is written to `<root>/etc/hosts`, the same place `steelman`
//! writes it at boot. Activation manages exactly these entries:
//!
//! - `/etc/passwd`, `/etc/group` (mode 0644) and `/etc/shadow` (mode 0600),
//!   rendered by [`SystemManifest::account_databases`], keeping the password
//!   hashes the running system's `/etc/shadow` has (`keep_passwords`);
//! - every manifest static file (mode 0644; the manifest has no mode field);
//! - every `Link` activation action, as a relative symlink to
//!   `<root>/profile/<source>` so it resolves both under an alternate staging
//!   root and on the booted system;
//! - `/etc/ruix/managed-files`, the list of the above.
//!
//! Every other file is left alone, so mutable state such as SSH host keys,
//! `machine-id` or `resolv.conf` survives activation. Entries that the
//! previous activation managed but the new manifest no longer lists are
//! removed. `CreateDirectory` actions create missing directories with their
//! mode; existing directories are not changed. `Exec` actions are not run.
//!
//! # Atomicity and recovery
//!
//! Every new entry is first written beside its target as `.ruix-new.<name>`
//! (fsynced, created without following symlinks). Parent directories are
//! created component by component and a symlink or non-directory in a parent
//! position is an error, so activation never writes through a symlink. Only
//! when every entry is staged are they installed: an existing target is
//! swapped with `renameat2(RENAME_EXCHANGE)`, which leaves the previous
//! contents at the temporary name, and a missing one is installed with
//! `RENAME_NOREPLACE`. A failure before the profile switch undoes every swap
//! in reverse order. Activation is therefore all-or-nothing per entry and
//! rolls back as a whole on error; it is not a single atomic operation across
//! entries if the process is killed mid-install. Leftover `.ruix-new.*` and
//! `.ruix-old.*` siblings of managed paths from an interrupted run are
//! removed at the start of the next activation, which then rewrites every
//! managed entry.
use ruix_common::{ActivationAction, SystemManifest, root_path};
use ruix_store::{Error, Generation, Result, Store};
use std::{
    collections::BTreeMap,
    ffi::CString,
    fs,
    io::Write,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ActivationError {
    #[error("activation failed at {step}: {source}")]
    Step {
        step: String,
        #[source]
        source: std::io::Error,
    },
    #[error("generation selection failed: {0}")]
    Selection(#[from] Error),
}

fn step(step: impl Into<String>) -> impl FnOnce(std::io::Error) -> ActivationError {
    let step = step.into();
    move |source| ActivationError::Step { step, source }
}

/// Root-relative path for a validated absolute root path.
fn relative(path: &str) -> std::result::Result<PathBuf, ActivationError> {
    let p = Path::new(path.strip_prefix('/').unwrap_or(""));
    if !root_path(path) || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(ActivationError::Step {
            step: format!("validate path {path}"),
            source: std::io::Error::other("unsafe path"),
        });
    }
    Ok(p.to_path_buf())
}

const MANAGED_LIST: &str = "/etc/ruix/managed-files";

#[derive(Clone, Debug)]
enum Entry {
    File { content: Vec<u8>, mode: u32 },
    Link { target: PathBuf },
}

/// Relative symlink text from `link`'s directory to `destination`, both
/// root-relative.
fn relative_link(link: &Path, destination: &Path) -> PathBuf {
    let depth = link.parent().map_or(0, |p| p.components().count());
    let mut out = PathBuf::new();
    for _ in 0..depth {
        out.push("..");
    }
    out.join(destination)
}

fn desired_entries(
    manifest: &SystemManifest,
) -> std::result::Result<BTreeMap<String, Entry>, ActivationError> {
    let db = manifest.account_databases();
    let mut entries = BTreeMap::new();
    for (path, content, mode) in [
        ("/etc/passwd", db.passwd, 0o644),
        ("/etc/group", db.group, 0o644),
        ("/etc/shadow", db.shadow, 0o600),
    ] {
        entries.insert(
            path.to_string(),
            Entry::File {
                content: content.into_bytes(),
                mode,
            },
        );
    }
    for (path, content) in &manifest.static_files {
        relative(path)?;
        entries.insert(
            path.clone(),
            Entry::File {
                content: content.as_bytes().to_vec(),
                mode: 0o644,
            },
        );
    }
    for action in &manifest.activation {
        if let ActivationAction::Link { source, target } = action {
            let link = relative(target)?;
            let destination = Path::new("profile").join(relative(source)?);
            if entries
                .insert(
                    target.clone(),
                    Entry::Link {
                        target: relative_link(&link, &destination),
                    },
                )
                .is_some()
            {
                return Err(ActivationError::Step {
                    step: format!("validate link target {target}"),
                    source: std::io::Error::other("target is already a managed file"),
                });
            }
        }
    }
    if entries.contains_key(MANAGED_LIST) {
        return Err(ActivationError::Step {
            step: format!("validate {MANAGED_LIST}"),
            source: std::io::Error::other("reserved for activation"),
        });
    }
    let mut list: String = entries.keys().map(|p| format!("{p}\n")).collect();
    list.push_str(MANAGED_LIST);
    list.push('\n');
    entries.insert(
        MANAGED_LIST.into(),
        Entry::File {
            content: list.into_bytes(),
            mode: 0o644,
        },
    );
    Ok(entries)
}

fn previous_entries(root: &Path) -> std::result::Result<Vec<String>, ActivationError> {
    let list = root.join(MANAGED_LIST.trim_start_matches('/'));
    match fs::symlink_metadata(&list) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(step(format!("read {MANAGED_LIST}"))(e)),
        Ok(meta) if !meta.is_file() => {
            return Err(ActivationError::Step {
                step: format!("read {MANAGED_LIST}"),
                source: std::io::Error::other("not a regular file"),
            });
        }
        Ok(_) => {}
    }
    let text = fs::read_to_string(&list).map_err(step(format!("read {MANAGED_LIST}")))?;
    // Ignore entries that are not safe paths rather than acting on them.
    Ok(text
        .lines()
        .filter(|p| root_path(p))
        .map(str::to_owned)
        .collect())
}

fn sibling(path: &Path, tag: &str) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    let mut tagged = std::ffi::OsString::from(format!(".ruix-{tag}."));
    tagged.push(name);
    path.with_file_name(tagged)
}

fn remove_stale(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Err(std::io::Error::other(format!(
            "{} is a directory",
            path.display()
        ))),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Create the parent directories of `rel` under `root` without following
/// symlinks; a symlink or non-directory in a parent position is an error.
fn ensure_parents(root: &Path, rel: &Path) -> std::io::Result<()> {
    let mut current = root.to_path_buf();
    if let Some(parent) = rel.parent() {
        for component in parent.components() {
            current.push(component);
            match fs::symlink_metadata(&current) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    return Err(std::io::Error::other(format!(
                        "{} is not a directory",
                        current.display()
                    )));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    fs::DirBuilder::new().mode(0o755).create(&current)?;
                }
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

/// Whether every parent of `rel` under `root` exists as a real directory.
fn parents_are_directories(root: &Path, rel: &Path) -> bool {
    let mut current = root.to_path_buf();
    rel.parent().is_none_or(|parent| {
        parent.components().all(|c| {
            current.push(c);
            fs::symlink_metadata(&current).is_ok_and(|m| m.is_dir())
        })
    })
}

fn write_staged(path: &Path, entry: &Entry) -> std::io::Result<()> {
    match entry {
        Entry::File { content, mode } => {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(*mode)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            file.set_permissions(fs::Permissions::from_mode(*mode))?;
            file.write_all(content)?;
            file.sync_all()
        }
        Entry::Link { target } => std::os::unix::fs::symlink(target, path),
    }
}

fn renameat2(from: &Path, to: &Path, flags: libc::c_uint) -> std::io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both paths are valid NUL-terminated strings for the call.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            flags,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        return Err(std::io::Error::other(format!(
            "renameat2 is not supported for {} ({error}); activation needs a kernel and filesystem with RENAME_EXCHANGE",
            to.to_string_lossy()
        )));
    }
    Err(error)
}

enum Installed {
    /// The target was swapped; the previous contents sit at `old`.
    Exchanged { target: PathBuf, old: PathBuf },
    /// The target did not exist before.
    Created { target: PathBuf },
    /// A previously managed entry was moved aside to `old`.
    Removed { target: PathBuf, old: PathBuf },
}

fn undo(installed: &[Installed]) {
    for item in installed.iter().rev() {
        let _ = match item {
            Installed::Exchanged { target, old } => {
                renameat2(old, target, libc::RENAME_EXCHANGE).and_then(|_| fs::remove_file(old))
            }
            Installed::Created { target } => fs::remove_file(target),
            Installed::Removed { target, old } => renameat2(old, target, libc::RENAME_NOREPLACE),
        };
    }
}

fn sync_dir(path: &Path) {
    if let Ok(dir) = fs::File::open(path) {
        let _ = dir.sync_all();
    }
}

/// Apply accounts and configuration, then atomically select the retained generation.
/// The root is an alternate filesystem root intended for tests and staging.
pub fn activate(
    store: &Store,
    manifest: &SystemManifest,
    id: &str,
    root: impl AsRef<Path>,
) -> std::result::Result<(), ActivationError> {
    manifest.validate().map_err(|e| ActivationError::Step {
        step: "validate manifest".into(),
        source: std::io::Error::other(e.to_string()),
    })?;
    let root = root.as_ref();
    fs::create_dir_all(root).map_err(step("create activation root"))?;
    let mut entries = desired_entries(manifest)?;
    // Passwords set on the running system are kept (keep_passwords).
    if let (Ok(old), Some(Entry::File { content, .. })) = (
        fs::read_to_string(root.join("etc/shadow")),
        entries.get_mut("/etc/shadow"),
    ) {
        let new = String::from_utf8_lossy(content).into_owned();
        *content = ruix_common::keep_passwords(&old, &new).into_bytes();
    }
    let previous = previous_entries(root)?;

    // Recovery: clear temporaries left by an interrupted activation.
    for path in entries.keys().chain(previous.iter()) {
        let rel = relative(path)?;
        if !parents_are_directories(root, &rel) {
            continue;
        }
        let target = root.join(rel);
        for tag in ["new", "old"] {
            remove_stale(&sibling(&target, tag)).map_err(step(format!("recover {path}")))?;
        }
    }

    for action in &manifest.activation {
        if let ActivationAction::CreateDirectory { path, mode, .. } = action {
            let rel = relative(path)?;
            ensure_parents(root, &rel).map_err(step(format!("create parent for {path}")))?;
            let dir = root.join(&rel);
            match fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    return Err(ActivationError::Step {
                        step: format!("create directory {path}"),
                        source: std::io::Error::other("exists and is not a directory"),
                    });
                }
                Err(_) => {
                    fs::DirBuilder::new()
                        .mode(*mode)
                        .create(&dir)
                        .map_err(step(format!("create directory {path}")))?;
                    fs::set_permissions(&dir, fs::Permissions::from_mode(*mode))
                        .map_err(step(format!("set mode of {path}")))?;
                }
            }
        }
    }

    // Stage every new entry; nothing visible changes yet.
    let mut staged = Vec::new();
    let stage_result = (|| -> std::result::Result<(), ActivationError> {
        for (path, entry) in &entries {
            let rel = relative(path)?;
            ensure_parents(root, &rel).map_err(step(format!("create parent for {path}")))?;
            let target = root.join(rel);
            if fs::symlink_metadata(&target).is_ok_and(|m| m.is_dir()) {
                return Err(ActivationError::Step {
                    step: format!("write {path}"),
                    source: std::io::Error::other("target is a directory"),
                });
            }
            let temp = sibling(&target, "new");
            write_staged(&temp, entry).map_err(step(format!("write {path}")))?;
            staged.push((path.clone(), target, temp));
        }
        Ok(())
    })();
    if let Err(e) = stage_result {
        for (_, _, temp) in &staged {
            let _ = fs::remove_file(temp);
        }
        return Err(e);
    }

    let removed: Vec<String> = previous
        .iter()
        .filter(|p| !entries.contains_key(*p))
        .cloned()
        .collect();
    let mut installed = Vec::new();
    let mut install_error = None;
    let old_profile = fs::read_link(root.join("profile")).ok();
    let selection = store.select_generation_with(id, root, || {
        let result = (|| -> std::result::Result<(), ActivationError> {
            for (path, target, temp) in &staged {
                if fs::symlink_metadata(target).is_ok() {
                    renameat2(temp, target, libc::RENAME_EXCHANGE)
                        .map_err(step(format!("install {path}")))?;
                    installed.push(Installed::Exchanged {
                        target: target.clone(),
                        old: temp.clone(),
                    });
                } else {
                    renameat2(temp, target, libc::RENAME_NOREPLACE)
                        .map_err(step(format!("install {path}")))?;
                    installed.push(Installed::Created {
                        target: target.clone(),
                    });
                }
            }
            for path in &removed {
                let rel = relative(path)?;
                if !parents_are_directories(root, &rel) {
                    continue;
                }
                let target = root.join(rel);
                match fs::symlink_metadata(&target) {
                    Ok(meta) if !meta.is_dir() => {
                        let old = sibling(&target, "old");
                        renameat2(&target, &old, libc::RENAME_NOREPLACE)
                            .map_err(step(format!("remove {path}")))?;
                        installed.push(Installed::Removed { target, old });
                    }
                    _ => {}
                }
            }
            Ok(())
        })();
        result.map_err(|e| {
            let message = e.to_string();
            install_error = Some(e);
            Error::Build(message)
        })
    });
    if let Err(e) = selection {
        undo(&installed);
        for (_, _, temp) in &staged {
            let _ = fs::remove_file(temp);
        }
        // Restore the previous profile if the switch itself failed late.
        let restore = root.join(".profile-restore");
        let _ = fs::remove_file(&restore);
        match old_profile {
            Some(old) => {
                if std::os::unix::fs::symlink(old, &restore).is_ok() {
                    let _ = fs::rename(&restore, root.join("profile"));
                }
            }
            None => {
                let _ = fs::remove_file(root.join("profile"));
            }
        }
        return Err(install_error.unwrap_or(ActivationError::Selection(e)));
    }
    for item in &installed {
        match item {
            Installed::Exchanged { target, old } | Installed::Removed { target, old } => {
                let _ = fs::remove_file(old);
                if let Some(parent) = target.parent() {
                    sync_dir(parent);
                }
            }
            Installed::Created { target } => {
                if let Some(parent) = target.parent() {
                    sync_dir(parent);
                }
            }
        }
    }
    Ok(())
}

pub fn create_generation(store: &mut Store, manifest: &SystemManifest) -> Result<Generation> {
    store.create_generation(manifest)
}

pub fn list_generations(store: &Store) -> Result<Vec<Generation>> {
    store.generations()
}

pub fn select_generation(store: &Store, id: &str, test_root: impl AsRef<Path>) -> Result<()> {
    store.select_generation(id, test_root)
}

/// A pre-selection failure hook supports activation preparation and deterministic
/// failure testing. The existing profile is unchanged until preparation succeeds.
pub fn select_generation_after_prepare<F>(
    store: &Store,
    id: &str,
    test_root: impl AsRef<Path>,
    prepare: F,
) -> Result<()>
where
    F: FnOnce() -> Result<()>,
{
    store.select_generation_with(id, test_root, prepare)
}

pub fn activation_error(message: impl Into<String>) -> Error {
    Error::Build(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruix_common::{AccountSpec, ActivationAction};
    use std::collections::{BTreeMap, BTreeSet};

    fn manifest() -> SystemManifest {
        SystemManifest {
            ir_version: 1,
            name: "base".into(),
            packages: BTreeSet::new(),
            accounts: BTreeMap::from([(
                "alice".into(),
                AccountSpec {
                    uid: 1000,
                    gid: 1000,
                    home: "/home/alice".into(),
                    shell: "/bin/sh".into(),
                    ..Default::default()
                },
            )]),
            static_files: BTreeMap::from([
                ("/etc/issue".into(), "hello\n".into()),
                ("/etc/hosts".into(), "127.0.0.1 localhost\n".into()),
            ]),
            activation: vec![
                ActivationAction::Link {
                    source: "/etc/issue".into(),
                    target: "/etc/motd".into(),
                },
                ActivationAction::CreateDirectory {
                    path: "/var/lib/app".into(),
                    mode: 0o750,
                    owner: None,
                    group: None,
                },
            ],
            services: BTreeMap::new(),
            provenance: BTreeMap::new(),
            ..Default::default()
        }
    }

    #[test]
    fn activates_accounts_and_configuration_and_reports_failed_step_before_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("store")).unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(root.join("etc/ssh")).unwrap();
        fs::write(root.join("etc/machine-id"), "unmanaged\n").unwrap();
        fs::write(root.join("etc/ssh/ssh_host_ed25519_key"), "key\n").unwrap();
        fs::write(root.join("etc/hosts"), "old hosts\n").unwrap();
        let first = manifest();
        let g1 = create_generation(&mut store, &first).unwrap();
        activate(&store, &first, &g1.id, &root).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("etc/passwd")).unwrap(),
            "root:x:0:0::/root:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/group")).unwrap(),
            "root:x:0:\nalice:x:1000:\n"
        );
        let shadow = fs::symlink_metadata(root.join("etc/shadow")).unwrap();
        assert_eq!(shadow.permissions().mode() & 0o7777, 0o600);
        assert_eq!(
            fs::read_to_string(root.join("etc/shadow")).unwrap(),
            "root:*:::::::\nalice:*:::::::\n"
        );
        // Root-path semantics: /etc/hosts lands at <root>/etc/hosts.
        assert_eq!(
            fs::read_to_string(root.join("etc/hosts")).unwrap(),
            "127.0.0.1 localhost\n"
        );
        assert!(!root.join("etc/etc").exists());
        // Unmanaged mutable state is preserved.
        assert_eq!(
            fs::read_to_string(root.join("etc/machine-id")).unwrap(),
            "unmanaged\n"
        );
        assert!(root.join("etc/ssh/ssh_host_ed25519_key").exists());
        // Links are relative to the final root, not the staging path.
        assert_eq!(
            fs::read_link(root.join("etc/motd")).unwrap(),
            PathBuf::from("../profile/etc/issue")
        );
        let dir = fs::metadata(root.join("var/lib/app")).unwrap();
        assert_eq!(dir.permissions().mode() & 0o7777, 0o750);
        assert!(fs::read_dir(root.join("etc")).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".ruix-")
        }));

        // A parent that is a regular file fails during staging; nothing
        // changes and the profile is not switched.
        fs::write(root.join("etc/blocked"), "file").unwrap();
        let mut broken = first.clone();
        broken.name = "broken".into();
        broken
            .static_files
            .insert("/etc/issue".into(), "changed\n".into());
        broken
            .static_files
            .insert("/etc/blocked/child".into(), "fail".into());
        let g2 = create_generation(&mut store, &broken).unwrap();
        let selected_before = fs::read_link(root.join("profile")).unwrap();
        let err = activate(&store, &broken, &g2.id, &root).unwrap_err();
        assert!(
            err.to_string()
                .contains("create parent for /etc/blocked/child"),
            "{err}"
        );
        assert_eq!(
            fs::read_link(root.join("profile")).unwrap(),
            selected_before
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/issue")).unwrap(),
            "hello\n"
        );
        assert!(!root.join("etc/.ruix-new.issue").exists());

        // An entry dropped by the next generation is removed; unmanaged
        // files still survive.
        let mut third = first.clone();
        third.name = "third".into();
        third.static_files.remove("/etc/hosts");
        let g3 = create_generation(&mut store, &third).unwrap();
        activate(&store, &third, &g3.id, &root).unwrap();
        assert!(!root.join("etc/hosts").exists());
        assert!(root.join("etc/machine-id").exists());
        assert!(root.join("etc/blocked").exists());
    }

    #[test]
    fn activation_never_writes_through_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("store")).unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(root.join("etc")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("etc/ruix")).unwrap();
        let mut m = manifest();
        m.static_files
            .insert("/etc/ruix/revision".into(), "x\n".into());
        let g = create_generation(&mut store, &m).unwrap();
        let err = activate(&store, &m, &g.id, &root).unwrap_err();
        assert!(err.to_string().contains("not a directory"), "{err}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert!(!root.join("profile").exists());
        // A symlink at a managed target is replaced, not followed.
        fs::remove_file(root.join("etc/ruix")).unwrap();
        let victim = outside.join("victim");
        fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, root.join("etc/issue")).unwrap();
        let m = manifest();
        let g = create_generation(&mut store, &m).unwrap();
        activate(&store, &m, &g.id, &root).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(
            fs::read_to_string(root.join("etc/issue")).unwrap(),
            "hello\n"
        );
    }

    #[test]
    fn interrupted_activation_leftovers_are_recovered() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("store")).unwrap();
        let root = temp.path().join("root");
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::write(root.join("etc/.ruix-new.issue"), "stale").unwrap();
        fs::write(root.join("etc/.ruix-old.passwd"), "stale").unwrap();
        let m = manifest();
        let g = create_generation(&mut store, &m).unwrap();
        activate(&store, &m, &g.id, &root).unwrap();
        assert!(!root.join("etc/.ruix-new.issue").exists());
        assert!(!root.join("etc/.ruix-old.passwd").exists());
        assert_eq!(
            fs::read_to_string(root.join("etc/issue")).unwrap(),
            "hello\n"
        );
    }
}

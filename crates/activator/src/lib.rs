//! Generation/profile activation facade. Store objects remain immutable; only
//! the profile symlink is switched, and current-system resolves through it.
use ruix_common::SystemManifest;
use ruix_store::{Error, Generation, Result, Store};
use std::{
    fs,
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

fn safe_relative(path: &str) -> Option<PathBuf> {
    let p = Path::new(path.strip_prefix('/')?);
    if p.as_os_str().is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(p.to_path_buf())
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
    let etc = root.join("etc");
    let stage = root.join(format!(".etc-activation-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| ActivationError::Step {
        step: "create staged /etc".into(),
        source: e,
    })?;
    let result = (|| -> std::result::Result<(), ActivationError> {
        let mut passwd = String::new();
        let mut groups = std::collections::BTreeMap::<u32, String>::new();
        for (name, account) in &manifest.accounts {
            passwd.push_str(&format!(
                "{}:x:{}:{}::{}:{}\n",
                name, account.uid, account.gid, account.home, account.shell
            ));
            groups.entry(account.gid).or_insert_with(|| {
                if manifest
                    .accounts
                    .get(name)
                    .is_some_and(|a| a.gid == account.gid)
                {
                    name.clone()
                } else {
                    format!("group{}", account.gid)
                }
            });
        }
        let group_text = groups
            .iter()
            .map(|(gid, name)| format!("{name}:x:{gid}:\n"))
            .collect::<String>();
        fs::write(stage.join("passwd"), passwd).map_err(|e| ActivationError::Step {
            step: "write /etc/passwd".into(),
            source: e,
        })?;
        fs::write(stage.join("group"), group_text).map_err(|e| ActivationError::Step {
            step: "write /etc/group".into(),
            source: e,
        })?;
        for (path, content) in &manifest.static_files {
            let relative = safe_relative(path).ok_or_else(|| ActivationError::Step {
                step: format!("validate static file {path}"),
                source: std::io::Error::other("unsafe path"),
            })?;
            let target = stage.join(relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| ActivationError::Step {
                    step: format!("create parent for {path}"),
                    source: e,
                })?;
            }
            fs::write(&target, content).map_err(|e| ActivationError::Step {
                step: format!("write {path}"),
                source: e,
            })?;
        }
        for action in &manifest.activation {
            if let ruix_common::ActivationAction::Link { source, target } = action {
                let src = safe_relative(source).ok_or_else(|| ActivationError::Step {
                    step: format!("validate link source {source}"),
                    source: std::io::Error::other("unsafe path"),
                })?;
                let dst = target
                    .strip_prefix("/etc/")
                    .and_then(|p| safe_relative(&format!("/{p}")))
                    .ok_or_else(|| ActivationError::Step {
                        step: format!("validate link target {target}"),
                        source: std::io::Error::other("unsafe path"),
                    })?;
                let link = stage.join(dst);
                if let Some(parent) = link.parent() {
                    fs::create_dir_all(parent).map_err(|e| ActivationError::Step {
                        step: format!("create link parent {target}"),
                        source: e,
                    })?;
                }
                std::os::unix::fs::symlink(root.join("profile").join(src), link).map_err(|e| {
                    ActivationError::Step {
                        step: format!("link {target} to {source}"),
                        source: e,
                    }
                })?;
            }
        }
        let backup = root.join(format!(".etc-previous-{}", std::process::id()));
        let _ = fs::remove_dir_all(&backup);
        if etc.exists() {
            fs::rename(&etc, &backup).map_err(|e| ActivationError::Step {
                step: "preserve existing /etc".into(),
                source: e,
            })?;
        }
        if let Err(e) = fs::rename(&stage, &etc) {
            if backup.exists() {
                let _ = fs::rename(&backup, &etc);
            }
            return Err(ActivationError::Step {
                step: "install staged /etc".into(),
                source: e,
            });
        }
        let old_profile = fs::read_link(root.join("profile")).ok();
        if let Err(e) = store.select_generation(id, root) {
            let _ = fs::remove_dir_all(&etc);
            if backup.exists() {
                let _ = fs::rename(&backup, &etc);
            }
            if let Some(old) = old_profile {
                let restore = root.join(format!(".profile-restore-{}", std::process::id()));
                let _ = fs::remove_file(&restore);
                if std::os::unix::fs::symlink(old, &restore).is_ok() {
                    let _ = fs::rename(restore, root.join("profile"));
                }
            } else {
                let _ = fs::remove_file(root.join("profile"));
            }
            return Err(ActivationError::Selection(e));
        }
        let _ = fs::remove_dir_all(backup);
        Ok(())
    })();
    if stage.exists() {
        let _ = fs::remove_dir_all(stage);
    }
    result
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
                },
            )]),
            static_files: BTreeMap::from([("/issue".into(), "hello\n".into())]),
            activation: vec![ActivationAction::Link {
                source: "/etc/issue".into(),
                target: "/etc/motd".into(),
            }],
            services: BTreeMap::new(),
            provenance: BTreeMap::new(),
        }
    }
    #[test]
    fn activates_accounts_and_configuration_and_reports_failed_step_before_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("store")).unwrap();
        let root = temp.path().join("root");
        let first = manifest();
        let g1 = create_generation(&mut store, &first).unwrap();
        activate(&store, &first, &g1.id, &root).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("etc/passwd")).unwrap(),
            "alice:x:1000:1000::/home/alice:/bin/sh\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/group")).unwrap(),
            "alice:x:1000:\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/issue")).unwrap(),
            "hello\n"
        );
        assert_eq!(
            fs::read_link(root.join("etc/motd")).unwrap(),
            root.join("profile/etc/issue")
        );
        let mut broken = first.clone();
        broken.name = "broken".into();
        broken
            .static_files
            .insert("/conflict".into(), "file".into());
        broken
            .static_files
            .insert("/conflict/child".into(), "fail".into());
        let g2 = create_generation(&mut store, &broken).unwrap();
        let selected_before = fs::read_link(root.join("profile")).unwrap();
        let err = activate(&store, &broken, &g2.id, &root).unwrap_err();
        assert!(
            err.to_string()
                .contains("create parent for /conflict/child")
        );
        assert_eq!(
            fs::read_link(root.join("profile")).unwrap(),
            selected_before
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/issue")).unwrap(),
            "hello\n"
        );
    }
}

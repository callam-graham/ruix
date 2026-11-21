//! Generation/profile activation facade. Store objects remain immutable; only
//! the profile symlink is switched, and current-system resolves through it.
use ruix_common::SystemManifest;
use ruix_store::{Error, Generation, Result, Store};
use std::path::Path;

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

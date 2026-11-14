//! Conservative extraction for declared source inputs.
use filetime::{FileTime, set_file_mtime};
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::{Component, Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("source: {0}")]
    Source(String),
    #[error("source I/O: {0}")]
    Io(#[from] io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;
const MAX_EXTRACTED: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

#[derive(Clone, Copy, Debug)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    TarXz,
}

/// Extract files, directories, and safe in-tree links into a new directory. Parent must be
/// trusted and exclusively controlled by the caller. No partial destination is
/// published after a malformed or unsupported entry.
pub fn unpack_archive(source: &Path, destination: &Path, format: ArchiveFormat) -> Result<()> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .ok_or_else(|| Error::Source("destination needs a filename".into()))?;
    if fs::symlink_metadata(destination).is_ok() {
        return Err(Error::Source("destination already exists".into()));
    }
    let stage = tempfile::Builder::new()
        .prefix(".ruix-unpack-")
        .tempdir_in(parent)?;
    let file = File::open(source)?;
    let reader: Box<dyn Read> = match format {
        ArchiveFormat::Tar => Box::new(file),
        ArchiveFormat::TarGz => Box::new(flate2::read::GzDecoder::new(file)),
        ArchiveFormat::TarXz => Box::new(xz2::read::XzDecoder::new(file)),
    };
    let mut archive = tar::Archive::new(reader);
    let mut total = 0u64;
    let mut symlinks = BTreeMap::<PathBuf, PathBuf>::new();
    let mut hardlinks = BTreeMap::<PathBuf, PathBuf>::new();
    for (i, entry) in archive
        .entries()
        .map_err(|e| Error::Source(format!("archive: {e}")))?
        .enumerate()
    {
        if i >= MAX_ENTRIES {
            return Err(Error::Source("archive entry limit exceeded".into()));
        }
        let mut entry = entry.map_err(|e| Error::Source(format!("archive entry: {e}")))?;
        // Global PAX fields can change the meaning of subsequent entries. Only
        // comments are harmless to ignore; reject all other global metadata.
        if entry.header().entry_type().is_pax_global_extensions() {
            if entry.size() > 1024 * 1024 {
                return Err(Error::Source("global PAX header too large".into()));
            }
            let extensions = entry
                .pax_extensions()
                .map_err(|e| Error::Source(format!("global PAX header: {e}")))?
                .ok_or_else(|| Error::Source("invalid global PAX header".into()))?;
            for extension in extensions {
                let extension =
                    extension.map_err(|e| Error::Source(format!("global PAX header: {e}")))?;
                if extension.key_bytes() != b"comment" {
                    return Err(Error::Source("unsupported global PAX metadata".into()));
                }
            }
            continue;
        }
        let raw = entry
            .path()
            .map_err(|e| Error::Source(format!("archive path: {e}")))?;
        let mut relative = PathBuf::new();
        for part in raw.components() {
            match part {
                Component::Normal(p) => relative.push(p),
                Component::CurDir => (),
                _ => {
                    return Err(Error::Source(format!(
                        "unsafe archive path {}",
                        raw.display()
                    )));
                }
            }
        }
        let kind = entry.header().entry_type();
        if relative.as_os_str().is_empty() {
            if kind.is_dir() {
                continue;
            }
            return Err(Error::Source("empty archive file path".into()));
        }
        let output = stage.path().join(&relative);
        if kind.is_dir() {
            fs::create_dir_all(&output)?;
        } else if kind.is_file() {
            total = total
                .checked_add(entry.size())
                .ok_or_else(|| Error::Source("archive size overflow".into()))?;
            if total > MAX_EXTRACTED {
                return Err(Error::Source("archive size limit exceeded".into()));
            }
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            let mode = if entry
                .header()
                .mode()
                .map_err(|e| Error::Source(format!("archive mode: {e}")))?
                & 0o111
                != 0
            {
                0o755
            } else {
                0o644
            };
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&output)?;
            let expected_size = entry.size();
            if io::copy(&mut entry, &mut out)? != expected_size {
                return Err(Error::Source(format!(
                    "truncated archive entry {}",
                    relative.display()
                )));
            }
            fs::set_permissions(&output, fs::Permissions::from_mode(mode))?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            let target = entry
                .link_name()
                .map_err(|e| Error::Source(format!("archive link: {e}")))?
                .ok_or_else(|| {
                    Error::Source(format!("missing link target: {}", relative.display()))
                })?
                .into_owned();
            if target.as_os_str().is_empty() || target.is_absolute() {
                return Err(Error::Source(format!(
                    "unsafe link target: {}",
                    target.display()
                )));
            }
            let links = if kind.is_symlink() {
                &mut symlinks
            } else {
                &mut hardlinks
            };
            if links.insert(relative.clone(), target).is_some() {
                return Err(Error::Source(format!(
                    "duplicate archive link: {}",
                    relative.display()
                )));
            }
        } else {
            return Err(Error::Source(format!(
                "unsupported archive entry type at {}",
                relative.display()
            )));
        }
    }
    // Consume compression trailers so corrupted gzip/xz checksums are reported.
    // Reject excessive trailing decompressed data as well.
    if io::copy(
        &mut archive.into_inner().take(MAX_EXTRACTED + 1),
        &mut io::sink(),
    )? > MAX_EXTRACTED
    {
        return Err(Error::Source("archive trailing data limit exceeded".into()));
    }
    // Defer every link until all regular entries are written. This prevents a
    // link from redirecting a later archive write outside the staging directory.
    // Resolve the entire symlink graph, not merely each textual target: a link
    // in an intermediate component can otherwise make a safe-looking `..` escape.
    for (path, target) in &symlinks {
        // An archive may not put another entry beneath a symbolic link. If it
        // did, creating that entry would change its actual parent directory and
        // make relative target validation unsound.
        for ancestor in path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            if symlinks.contains_key(ancestor) {
                return Err(Error::Source(format!(
                    "entry below symlink: {}",
                    path.display()
                )));
            }
        }
        validate_symlink(path, target, &symlinks)?;
    }
    for (path, target) in &hardlinks {
        let mut relative = PathBuf::new();
        for part in target.components() {
            match part {
                Component::Normal(part) => relative.push(part),
                Component::CurDir => (),
                _ => {
                    return Err(Error::Source(format!(
                        "unsafe hardlink target: {}",
                        target.display()
                    )));
                }
            }
        }
        if relative.as_os_str().is_empty()
            || !fs::symlink_metadata(stage.path().join(&relative))?.is_file()
        {
            return Err(Error::Source(format!(
                "hardlink target is not a regular file: {}",
                target.display()
            )));
        }
        let destination = stage.path().join(path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::hard_link(stage.path().join(relative), destination)?;
    }
    for (path, target) in &symlinks {
        let destination = stage.path().join(path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        symlink(target, destination)?;
    }
    fn normalize(path: &Path) -> Result<()> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_symlink() {
            return Ok(());
        }
        if metadata.is_dir() {
            for e in fs::read_dir(path)? {
                normalize(&e?.path())?;
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        set_file_mtime(path, FileTime::from_unix_time(1, 0))?;
        Ok(())
    }
    normalize(stage.path())?;
    let persisted = stage.keep();
    if let Err(e) = fs::rename(&persisted, parent.join(name)) {
        let _ = fs::remove_dir_all(&persisted);
        return Err(e.into());
    }
    Ok(())
}

fn validate_symlink(path: &Path, target: &Path, links: &BTreeMap<PathBuf, PathBuf>) -> Result<()> {
    fn components(path: &Path) -> Result<VecDeque<OsString>> {
        let mut out = VecDeque::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => out.push_back(part.to_os_string()),
                Component::CurDir => (),
                Component::ParentDir => out.push_back(OsString::from("..")),
                _ => {
                    return Err(Error::Source(format!(
                        "absolute link target: {}",
                        path.display()
                    )));
                }
            }
        }
        Ok(out)
    }
    let mut current = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
    let mut pending = components(target)?;
    let mut followed = 0;
    while let Some(component) = pending.pop_front() {
        if component == OsStr::new("..") {
            if !current.pop() {
                return Err(Error::Source(format!(
                    "link escapes archive: {}",
                    path.display()
                )));
            }
            continue;
        }
        current.push(component);
        if let Some(next) = links.get(&current) {
            followed += 1;
            if followed > 40 {
                return Err(Error::Source(format!(
                    "cyclic or excessive links: {}",
                    path.display()
                )));
            }
            current.pop();
            let mut expansion = components(next)?;
            expansion.append(&mut pending);
            pending = expansion;
        }
    }
    Ok(())
}

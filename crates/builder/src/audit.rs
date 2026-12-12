//! Static ELF and script runtime audit against a declared runtime view.
//!
//! A runtime view is a directory whose entries are symlinks placed at logical
//! paths (`/ruix/store/<object>`, runtime mount destinations) pointing at the
//! backing host objects. Resolution happens logically: symlinks that belong to
//! the view are followed to their backing object, while symlinks found *inside*
//! a backing object are re-resolved against the view, so no host path outside
//! the declared objects is ever consulted. Paths are normalised lexically and
//! `..` may not climb above the view root.
use crate::Error;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_LINK_HOPS: usize = 40;
const STORE_PREFIX: &str = "/ruix/store/";
const DEFAULT_LIBRARY_DIRS: &[&str] = &[
    "/lib",
    "/lib64",
    "/usr/lib",
    "/usr/lib64",
    "/lib/x86_64-linux-gnu",
];

/// ELF runtime requirements extracted without executing the inspected file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElfRequirements {
    pub interpreter: Option<String>,
    pub needed: Vec<String>,
    pub search_paths: Vec<String>,
}

fn has_magic(path: &Path, magic: &[u8]) -> Result<bool, Error> {
    let mut file = fs::File::open(path)?;
    let mut head = vec![0u8; magic.len()];
    let mut read = 0;
    while read < head.len() {
        match file.read(&mut head[read..])? {
            0 => return Ok(false),
            n => read += n,
        }
    }
    Ok(head == magic)
}

/// Read the ELF interpreter, DT_NEEDED entries, and RPATH/RUNPATH.
/// Non-ELF inputs return `Ok(None)` after reading only their first bytes.
pub fn elf_requirements(path: &Path) -> Result<Option<ElfRequirements>, Error> {
    if !has_magic(path, b"\x7fELF")? {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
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

/// Return the interpreter named by a `#!` line, reading at most one line.
pub fn script_interpreter(path: &Path) -> Result<Option<String>, Error> {
    if !has_magic(path, b"#!")? {
        return Ok(None);
    }
    let mut head = Vec::new();
    fs::File::open(path)?.take(256).read_to_end(&mut head)?;
    let line = head[2..].split(|b| *b == b'\n').next().unwrap_or_default();
    let line = String::from_utf8_lossy(line);
    let interpreter = line
        .split_whitespace()
        .next()
        .ok_or_else(|| Error::Invalid(format!("{}: empty #! line", path.display())))?;
    Ok(Some(interpreter.to_owned()))
}

/// Lexically normalise an absolute logical path. `..` above `/` is an error.
fn normalize(logical: &str) -> Result<Vec<String>, Error> {
    if !logical.starts_with('/') {
        return Err(Error::Invalid(format!(
            "runtime path {logical} is not absolute"
        )));
    }
    let mut out: Vec<String> = Vec::new();
    for c in logical.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if out.pop().is_none() {
                    return Err(Error::Invalid(format!(
                        "runtime path {logical} escapes the runtime view"
                    )));
                }
            }
            c => out.push(c.to_owned()),
        }
    }
    Ok(out)
}

fn join_logical(parts: &[String]) -> String {
    format!("/{}", parts.join("/"))
}

struct View<'a> {
    roots: &'a [PathBuf],
    /// Store objects that contain audited host files but are not themselves
    /// part of the view (e.g. the output being audited).
    objects: Vec<(Vec<String>, PathBuf)>,
}

impl View<'_> {
    /// Resolve a logical path to `(host file, final logical path)`.
    fn resolve(&self, logical: &str) -> Result<Option<(PathBuf, String)>, Error> {
        let mut hops = 0;
        self.resolve_parts(normalize(logical)?, &mut hops)
    }

    fn resolve_parts(
        &self,
        parts: Vec<String>,
        hops: &mut usize,
    ) -> Result<Option<(PathBuf, String)>, Error> {
        for (prefix, host) in &self.objects {
            if parts.starts_with(prefix) {
                let rest = parts[prefix.len()..].to_vec();
                return self.walk(host.clone(), prefix.clone(), false, rest, hops);
            }
        }
        for root in self.roots {
            if let Some(found) = self.walk(root.clone(), Vec::new(), true, parts.clone(), hops)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    fn walk(
        &self,
        mut host: PathBuf,
        mut done: Vec<String>,
        mut in_view: bool,
        rest: Vec<String>,
        hops: &mut usize,
    ) -> Result<Option<(PathBuf, String)>, Error> {
        let mut queue = rest.into_iter();
        while let Some(part) = queue.next() {
            let candidate = host.join(&part);
            let meta = match fs::symlink_metadata(&candidate) {
                Ok(m) => m,
                Err(e)
                    if e.kind() == std::io::ErrorKind::NotFound
                        || e.raw_os_error() == Some(libc::ENOTDIR) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(e.into()),
            };
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&candidate)?;
                if in_view {
                    // A view entry: follow it to the declared backing object.
                    host = if target.is_absolute() {
                        target
                    } else {
                        host.join(target)
                    };
                    in_view = false;
                    done.push(part);
                    continue;
                }
                *hops += 1;
                if *hops > MAX_LINK_HOPS {
                    return Err(Error::Invalid(format!(
                        "too many symlinks resolving {}",
                        join_logical(&done)
                    )));
                }
                let target = target
                    .to_str()
                    .ok_or_else(|| Error::Invalid("non-UTF-8 symlink target".into()))?
                    .to_owned();
                let mut logical = if target.starts_with('/') {
                    target
                } else {
                    format!("{}/{target}", join_logical(&done))
                };
                for rest in queue {
                    logical.push('/');
                    logical.push_str(&rest);
                }
                return self.resolve_parts(normalize(&logical)?, hops);
            }
            done.push(part);
            host = candidate;
            if !meta.is_dir() && queue.len() > 0 {
                return Ok(None);
            }
        }
        if fs::metadata(&host).map(|m| m.is_file()).unwrap_or(false) {
            Ok(Some((host, join_logical(&done))))
        } else {
            Ok(None)
        }
    }
}

/// Derive a logical store location for a host file from the nearest ancestor
/// whose name looks like a store object (`<52 base32>-<name>`).
fn store_location(host: &Path) -> Option<(Vec<String>, PathBuf, String)> {
    let mut object_root = None;
    for ancestor in host.ancestors() {
        let name = ancestor.file_name()?.to_str()?;
        let bytes = name.as_bytes();
        if bytes.len() > 53
            && bytes[52] == b'-'
            && bytes[..52]
                .iter()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        {
            object_root = Some((ancestor.to_path_buf(), name.to_owned()));
        }
        if object_root.is_some() {
            break;
        }
    }
    let (root, name) = object_root?;
    let rel = host.strip_prefix(&root).ok()?;
    let mut logical = format!("{STORE_PREFIX}{name}");
    for c in rel.components() {
        logical.push('/');
        logical.push_str(c.as_os_str().to_str()?);
    }
    Some((
        vec!["ruix".into(), "store".into(), name.clone()],
        root,
        logical,
    ))
}

fn expand_search_path(entry: &str, origin: Option<&str>, file: &Path) -> Result<String, Error> {
    for token in ["$LIB", "${LIB}", "$PLATFORM", "${PLATFORM}"] {
        if entry.contains(token) {
            return Err(Error::Invalid(format!(
                "{}: unsupported dynamic string token in search path {entry}",
                file.display()
            )));
        }
    }
    let expanded = if entry.contains("$ORIGIN") || entry.contains("${ORIGIN}") {
        let origin = origin.ok_or_else(|| {
            Error::Invalid(format!(
                "{}: cannot resolve $ORIGIN outside a store object",
                file.display()
            ))
        })?;
        entry
            .replace("${ORIGIN}", origin)
            .replace("$ORIGIN", origin)
    } else {
        entry.to_owned()
    };
    if !expanded.starts_with('/') {
        return Err(Error::Invalid(format!(
            "{}: relative library search path {entry}",
            file.display()
        )));
    }
    Ok(expanded)
}

/// Check that every declared dynamic dependency exists in the provided runtime
/// roots. Search paths are resolved inside each root; no host library
/// directories are consulted. Scripts are ignored.
pub fn audit_elf(path: &Path, runtime_roots: &[PathBuf]) -> Result<(), Error> {
    audit(path, runtime_roots, false)
}

/// Like [`audit_elf`], but also requires a `#!` script's interpreter (and its
/// ELF closure) to resolve inside the runtime view. Used for executed builders.
pub fn audit_executable(path: &Path, runtime_roots: &[PathBuf]) -> Result<(), Error> {
    audit(path, runtime_roots, true)
}

fn audit(path: &Path, runtime_roots: &[PathBuf], scripts: bool) -> Result<(), Error> {
    let mut view = View {
        roots: runtime_roots,
        objects: Vec::new(),
    };
    let initial_logical = match store_location(path) {
        Some((prefix, root, logical)) => {
            view.objects.push((prefix, root));
            Some(logical)
        }
        None => None,
    };
    let mut pending = vec![(path.to_path_buf(), initial_logical)];
    let mut visited = BTreeSet::new();
    // glibc's loader searches its own library directory by default (its
    // slibdir, here the glibc output's lib/): once a program names a glibc
    // loader, that directory resolves its libraries and theirs.
    let mut loader_dirs: Vec<String> = Vec::new();
    while let Some((current, logical)) = pending.pop() {
        let key = fs::canonicalize(&current).unwrap_or_else(|_| current.clone());
        if !visited.insert(key) {
            continue;
        }
        let resolve = |wanted: &str, what: &str| -> Result<(PathBuf, Option<String>), Error> {
            view.resolve(wanted)?
                .map(|(host, logical)| (host, Some(logical)))
                .ok_or_else(|| {
                    Error::Invalid(format!("{}: missing {what} {wanted}", current.display()))
                })
        };
        if scripts && let Some(interpreter) = script_interpreter(&current)? {
            if !interpreter.starts_with('/') {
                return Err(Error::Invalid(format!(
                    "{}: relative script interpreter {interpreter}",
                    current.display()
                )));
            }
            pending.push(resolve(&interpreter, "script interpreter")?);
            continue;
        }
        let Some(req) = elf_requirements(&current)? else {
            continue;
        };
        if let Some(interpreter) = &req.interpreter {
            if !interpreter.starts_with('/') {
                return Err(Error::Invalid(format!(
                    "{}: relative ELF interpreter {interpreter}",
                    current.display()
                )));
            }
            pending.push(resolve(interpreter, "ELF interpreter")?);
            if let Some((dir, name)) = interpreter.rsplit_once('/')
                && name.starts_with("ld-linux")
                && !loader_dirs.iter().any(|d| d == dir)
            {
                loader_dirs.push(dir.to_owned());
            }
        }
        let origin = logical
            .as_deref()
            .and_then(|l| l.rsplit_once('/').map(|(dir, _)| dir.to_owned()))
            .map(|dir| if dir.is_empty() { "/".to_owned() } else { dir });
        // A library of glibc itself, beside its loader.
        if req.interpreter.is_none()
            && let Some(dir) = &origin
            && !loader_dirs.iter().any(|d| d == dir)
            && view
                .resolve(&format!("{dir}/ld-linux-x86-64.so.2"))?
                .is_some()
        {
            loader_dirs.push(dir.clone());
        }
        let mut dirs = Vec::new();
        for entry in &req.search_paths {
            dirs.push(expand_search_path(entry, origin.as_deref(), &current)?);
        }
        dirs.extend(loader_dirs.iter().cloned());
        dirs.extend(DEFAULT_LIBRARY_DIRS.iter().map(|d| (*d).to_owned()));
        for needed in &req.needed {
            if needed.contains('/') {
                if !needed.starts_with('/') {
                    return Err(Error::Invalid(format!(
                        "{}: relative DT_NEEDED path {needed}",
                        current.display()
                    )));
                }
                pending.push(resolve(needed, "DT_NEEDED")?);
                continue;
            }
            let mut found = None;
            for dir in &dirs {
                if let Some((host, logical)) = view.resolve(&format!("{dir}/{needed}"))? {
                    found = Some((host, Some(logical)));
                    break;
                }
            }
            pending.push(found.ok_or_else(|| {
                Error::Invalid(format!(
                    "{}: unresolved DT_NEEDED {needed}",
                    current.display()
                ))
            })?);
        }
    }
    Ok(())
}

/// Resolve a logical path inside a runtime view directory to its backing host
/// file, without consulting host paths outside the declared objects.
pub(crate) fn resolve_in_view(view: &Path, logical: &str) -> Result<Option<PathBuf>, Error> {
    let roots = [view.to_path_buf()];
    let view = View {
        roots: &roots,
        objects: Vec::new(),
    };
    Ok(view.resolve(logical)?.map(|(host, _)| host))
}

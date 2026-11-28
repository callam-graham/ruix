//! Host-side file operations confined beneath a directory root.
//!
//! Build trees and output directories are writable by sandboxed builds, so a
//! build can plant symlinks there between phases. Every host-side access the
//! builder performs in those trees walks one component at a time with
//! `O_NOFOLLOW`, so no planted symlink is ever dereferenced by the host
//! process. Sandboxed processes are dead (bubblewrap kills its PID namespace)
//! before host-side operations run, so there is no concurrent modification.
use crate::Error;
use std::{
    ffi::{CStr, CString, OsStr},
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

const MAX_DEPTH: usize = 256;
const MAX_LINK_HOPS: usize = 40;

/// Split a safe relative path into components, rejecting absolute paths,
/// empty, `.` and `..` components, and NUL bytes.
pub(crate) fn components(relative: &str) -> Result<Vec<&str>, Error> {
    if relative.is_empty() || relative.starts_with('/') || relative.contains('\0') {
        return Err(Error::Invalid(format!("unsafe build path {relative:?}")));
    }
    let parts: Vec<&str> = relative.split('/').collect();
    if parts
        .iter()
        .any(|c| c.is_empty() || *c == "." || *c == "..")
    {
        return Err(Error::Invalid(format!("unsafe build path {relative:?}")));
    }
    Ok(parts)
}

fn cstring(s: &OsStr) -> io::Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn check(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

fn symlink_refusal(e: io::Error, what: &str) -> Error {
    match e.raw_os_error() {
        Some(libc::ELOOP) | Some(libc::ENOTDIR) => Error::Invalid(format!(
            "refusing to follow a symlink or non-directory at {what}"
        )),
        _ => Error::Io(e),
    }
}

/// Open a trusted directory (one the builder created itself).
pub(crate) fn open_root(path: &Path) -> Result<OwnedFd, Error> {
    let c = cstring(path.as_os_str())?;
    let fd = check(unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_DIRECTORY | libc::O_RDONLY | libc::O_CLOEXEC,
        )
    })?;
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn openat(
    dir: &OwnedFd,
    name: &str,
    flags: libc::c_int,
    mode: libc::mode_t,
) -> io::Result<OwnedFd> {
    let c = cstring(OsStr::new(name))?;
    let fd = check(unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode as libc::c_uint,
        )
    })?;
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_subdir(dir: &OwnedFd, name: &str) -> io::Result<OwnedFd> {
    openat(dir, name, libc::O_DIRECTORY | libc::O_RDONLY, 0)
}

fn mkdirat(dir: &OwnedFd, name: &str, mode: libc::mode_t) -> io::Result<()> {
    let c = cstring(OsStr::new(name))?;
    check(unsafe { libc::mkdirat(dir.as_raw_fd(), c.as_ptr(), mode) }).map(|_| ())
}

/// Walk `parts` beneath `root`, refusing symlinks and non-directories, and
/// optionally creating missing directories (mode 0755).
pub(crate) fn open_dir_in(root: OwnedFd, parts: &[&str], create: bool) -> Result<OwnedFd, Error> {
    let mut dir = root;
    for part in parts {
        dir = match open_subdir(&dir, part) {
            Ok(next) => next,
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                match mkdirat(&dir, part, 0o755) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
                open_subdir(&dir, part).map_err(|e| symlink_refusal(e, part))?
            }
            Err(e) => return Err(symlink_refusal(e, part)),
        };
    }
    Ok(dir)
}

pub(crate) fn open_dir(root: &Path, relative: &str, create: bool) -> Result<OwnedFd, Error> {
    open_dir_in(open_root(root)?, &components(relative)?, create)
}

/// Open the parent directory of `relative` and return it with the final name.
pub(crate) fn open_parent<'a>(
    root: &Path,
    relative: &'a str,
    create: bool,
) -> Result<(OwnedFd, &'a str), Error> {
    let parts = components(relative)?;
    let (name, parents) = parts.split_last().expect("components are non-empty");
    Ok((open_dir_in(open_root(root)?, parents, create)?, name))
}

/// Create or truncate a regular file beneath `root`; never writes through a
/// symlink at the final component or in any parent.
pub(crate) fn create_file(root: &Path, relative: &str, mode: u32) -> Result<File, Error> {
    let (dir, name) = open_parent(root, relative, true)?;
    create_file_at(&dir, name, mode)
}

fn create_file_at(dir: &OwnedFd, name: &str, mode: u32) -> Result<File, Error> {
    let fd = openat(
        dir,
        name,
        libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
        mode as libc::mode_t,
    )
    .map_err(|e| symlink_refusal(e, name))?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(Error::Invalid(format!("{name} is not a regular file")));
    }
    Ok(file)
}

/// Open an existing regular file beneath `root` for reading.
pub(crate) fn open_file(root: &Path, relative: &str) -> Result<File, Error> {
    let (dir, name) = open_parent(root, relative, false)?;
    open_file_at(&dir, name)
}

fn open_file_at(dir: &OwnedFd, name: &str) -> Result<File, Error> {
    // O_NONBLOCK keeps a planted FIFO from blocking the host process.
    let fd = openat(dir, name, libc::O_RDONLY | libc::O_NONBLOCK, 0)
        .map_err(|e| symlink_refusal(e, name))?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(Error::Invalid(format!("{name} is not a regular file")));
    }
    Ok(file)
}

pub(crate) fn read_to_string(root: &Path, relative: &str) -> Result<String, Error> {
    let mut s = String::new();
    open_file(root, relative)?.read_to_string(&mut s)?;
    Ok(s)
}

pub(crate) fn write_file(root: &Path, relative: &str, contents: &[u8]) -> Result<(), Error> {
    create_file(root, relative, 0o644)?.write_all(contents)?;
    Ok(())
}

/// Read at most the final `limit` bytes of a regular file beneath `root`.
pub(crate) fn read_tail(root: &Path, relative: &str, limit: u64) -> Result<String, Error> {
    let mut file = open_file(root, relative)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(limit)))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn symlink(root: &Path, relative: &str, target: &str) -> Result<(), Error> {
    let (dir, name) = open_parent(root, relative, true)?;
    symlinkat(target.as_bytes(), &dir, name)
}

fn symlinkat(target: &[u8], dir: &OwnedFd, name: &str) -> Result<(), Error> {
    let t = CString::new(target).map_err(|_| Error::Invalid("NUL in symlink target".into()))?;
    let n = cstring(OsStr::new(name))?;
    check(unsafe { libc::symlinkat(t.as_ptr(), dir.as_raw_fd(), n.as_ptr()) })?;
    Ok(())
}

fn lstat_at(dir: &OwnedFd, name: &str) -> io::Result<libc::stat> {
    let c = cstring(OsStr::new(name))?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    check(unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            c.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    })?;
    Ok(st)
}

fn readlink_at(dir: &OwnedFd, name: &str) -> io::Result<Vec<u8>> {
    let c = cstring(OsStr::new(name))?;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    let n = unsafe {
        libc::readlinkat(
            dir.as_raw_fd(),
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(n as usize);
    Ok(buf)
}

/// File type of `relative` beneath `root` without following a final symlink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Dir,
    Symlink,
    Other,
}

fn kind(st: &libc::stat) -> Kind {
    match st.st_mode & libc::S_IFMT {
        libc::S_IFREG => Kind::File,
        libc::S_IFDIR => Kind::Dir,
        libc::S_IFLNK => Kind::Symlink,
        _ => Kind::Other,
    }
}

pub(crate) fn kind_of(root: &Path, relative: &str) -> Result<Option<Kind>, Error> {
    let (dir, name) = match open_parent(root, relative, false) {
        Ok(v) => v,
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match lstat_at(&dir, name) {
        Ok(st) => Ok(Some(kind(&st))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// List directory entry names (sorted) with their types, without following.
pub(crate) fn list_dir_fd(dir: &OwnedFd) -> Result<Vec<(String, Kind)>, Error> {
    let dup = check(unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) })?;
    let stream = unsafe { libc::fdopendir(dup) };
    if stream.is_null() {
        let e = io::Error::last_os_error();
        unsafe { libc::close(dup) };
        return Err(e.into());
    }
    let mut names = Vec::new();
    loop {
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        let name = name.to_bytes();
        if name == b"." || name == b".." {
            continue;
        }
        names.push(String::from_utf8_lossy(name).into_owned());
    }
    unsafe { libc::closedir(stream) };
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let k = lstat_at(dir, &name)
            .map(|st| kind(&st))
            .unwrap_or(Kind::Other);
        out.push((name, k));
    }
    Ok(out)
}

pub(crate) fn list_dir(root: &Path, relative: Option<&str>) -> Result<Vec<(String, Kind)>, Error> {
    let dir = match relative {
        Some(r) => open_dir(root, r, false)?,
        None => open_root(root)?,
    };
    list_dir_fd(&dir)
}

/// Copy options for [`copy_at`].
#[derive(Clone, Copy)]
pub(crate) struct CopyOptions {
    /// Add owner write permission to every copied file and directory.
    pub make_writable: bool,
}

/// Copy `src_name` in `src_dir` to `dst_name` in `dst_dir`. Symlinks are
/// recreated verbatim, never dereferenced; regular files keep their mode bits
/// and modification time; directories are merged; other file types fail.
pub(crate) fn copy_at(
    src_dir: &OwnedFd,
    src_name: &str,
    dst_dir: &OwnedFd,
    dst_name: &str,
    options: CopyOptions,
) -> Result<(), Error> {
    copy_inner(src_dir, src_name, dst_dir, dst_name, options, 0)
}

fn copy_inner(
    src_dir: &OwnedFd,
    src_name: &str,
    dst_dir: &OwnedFd,
    dst_name: &str,
    options: CopyOptions,
    depth: usize,
) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Invalid("copied tree exceeds maximum depth".into()));
    }
    let st = lstat_at(src_dir, src_name)?;
    match kind(&st) {
        Kind::Symlink => symlinkat(&readlink_at(src_dir, src_name)?, dst_dir, dst_name),
        Kind::Dir => {
            match mkdirat(dst_dir, dst_name, 0o755) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            let src = open_subdir(src_dir, src_name).map_err(|e| symlink_refusal(e, src_name))?;
            let dst = open_subdir(dst_dir, dst_name).map_err(|e| symlink_refusal(e, dst_name))?;
            for (name, _) in list_dir_fd(&src)? {
                copy_inner(&src, &name, &dst, &name, options, depth + 1)?;
            }
            Ok(())
        }
        Kind::File => {
            let mut from = open_file_at(src_dir, src_name)?;
            let mut to = create_file_at(dst_dir, dst_name, 0o600)?;
            io::copy(&mut from, &mut to)?;
            let mut mode = st.st_mode & 0o7777;
            if options.make_writable {
                mode |= 0o200;
            }
            check(unsafe { libc::fchmod(to.as_raw_fd(), mode) })?;
            // Preserve the source mtime: copying stamps every file with "now",
            // so a source tree whose generated files sort before their
            // generators (e.g. arparse.c vs arparse.y) would look stale and
            // make would regenerate them with tools the sandbox may lack.
            let times = [
                libc::timespec {
                    tv_sec: 0,
                    tv_nsec: libc::UTIME_OMIT,
                },
                libc::timespec {
                    tv_sec: st.st_mtime,
                    tv_nsec: st.st_mtime_nsec,
                },
            ];
            check(unsafe { libc::futimens(to.as_raw_fd(), times.as_ptr()) })?;
            Ok(())
        }
        Kind::Other => Err(Error::Invalid(format!(
            "cannot copy special file {src_name}"
        ))),
    }
}

/// Resolve `relative` inside a sandbox-visible tree mounted at `mount_point`
/// (for the build tree, `/tmp`). Symlinks are resolved against the sandbox
/// view: absolute targets must stay beneath `mount_point`, relative targets
/// may not climb above the tree root. Returns the tree-relative path of the
/// final non-symlink object.
pub(crate) fn resolve_in_tree(
    root: &Path,
    relative: &str,
    mount_point: &str,
) -> Result<String, Error> {
    let mut pending: Vec<String> = components(relative)?
        .into_iter()
        .rev()
        .map(str::to_owned)
        .collect();
    let mut resolved: Vec<String> = Vec::new();
    let mut hops = 0;
    while let Some(part) = pending.pop() {
        let joined = if resolved.is_empty() {
            part.clone()
        } else {
            format!("{}/{part}", resolved.join("/"))
        };
        match kind_of(root, &joined)? {
            Some(Kind::Symlink) => {
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    return Err(Error::Invalid(format!("too many symlinks at {relative}")));
                }
                let (dir, name) = open_parent(root, &joined, false)?;
                let target = String::from_utf8(readlink_at(&dir, name)?)
                    .map_err(|_| Error::Invalid("non-UTF-8 symlink target".into()))?;
                let (mut base, tail) = if let Some(rest) = target.strip_prefix('/') {
                    let inside = rest
                        .strip_prefix(mount_point.trim_start_matches('/'))
                        .filter(|r| r.is_empty() || r.starts_with('/'))
                        .ok_or_else(|| {
                            Error::Invalid(format!(
                                "{relative}: symlink target {target} leaves the build tree"
                            ))
                        })?;
                    (Vec::new(), inside.to_owned())
                } else {
                    (resolved.clone(), target.clone())
                };
                for c in tail.split('/').filter(|c| !c.is_empty() && *c != ".") {
                    if c == ".." {
                        if base.pop().is_none() {
                            return Err(Error::Invalid(format!(
                                "{relative}: symlink target {target} leaves the build tree"
                            )));
                        }
                    } else {
                        base.push(c.to_owned());
                    }
                }
                resolved = Vec::new();
                for c in base.into_iter().rev() {
                    pending.push(c);
                }
            }
            Some(_) => resolved.push(part),
            None => {
                return Err(Error::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{relative} does not exist in the build tree"),
                )));
            }
        }
    }
    if resolved.is_empty() {
        return Err(Error::Invalid(format!(
            "{relative} resolves to the tree root"
        )));
    }
    Ok(resolved.join("/"))
}

/// Set the permission bits of an existing regular file beneath `root`.
pub(crate) fn set_mode(root: &Path, relative: &str, mode: u32) -> Result<(), Error> {
    let file = open_file(root, relative)?;
    check(unsafe { libc::fchmod(file.as_raw_fd(), mode as libc::mode_t) })?;
    Ok(())
}

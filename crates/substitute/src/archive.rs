//! The canonical tree stream, `ruix-tree-v1`: the serialisation whose
//! SHA-256 the store records as an output's content hash
//! (`ruix-store`'s `content_hash`), used unchanged as the archive format.
//!
//! ```text
//! stream  = "ruix-tree-v1\n" item
//! item    = "f" exec:u8 len:u64 bytes        (regular file; exec is 0 or 1)
//!         | "d" count:u64 (namelen:u64 name item){count}
//!         | "l" len:u64 target               (symbolic link)
//! ```
//!
//! Integers are big-endian; directory entries are sorted bytewise. Owners,
//! times and other mode bits are not represented.

use crate::{Error, Result, hex};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

pub const MAGIC: &[u8] = b"ruix-tree-v1\n";

/// Deepest directory nesting `unpack` accepts.
pub const MAX_DEPTH: usize = 256;

/// Write the canonical stream of the tree at `path` to `out`.
pub fn write_tree(path: &Path, out: &mut impl Write) -> Result<()> {
    out.write_all(MAGIC)?;
    write_item(path, out)
}

fn write_item(path: &Path, out: &mut impl Write) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    let ty = meta.file_type();
    if ty.is_file() {
        out.write_all(b"f")?;
        out.write_all(&[u8::from(meta.permissions().mode() & 0o111 != 0)])?;
        out.write_all(&meta.len().to_be_bytes())?;
        let copied = io::copy(&mut File::open(path)?, out)?;
        if copied != meta.len() {
            return Err(Error::Archive(format!(
                "{} changed while being archived",
                path.display()
            )));
        }
    } else if ty.is_dir() {
        out.write_all(b"d")?;
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by(|a, b| a.file_name().as_bytes().cmp(b.file_name().as_bytes()));
        out.write_all(&(entries.len() as u64).to_be_bytes())?;
        for entry in entries {
            let name = entry.file_name();
            out.write_all(&(name.as_bytes().len() as u64).to_be_bytes())?;
            out.write_all(name.as_bytes())?;
            write_item(&entry.path(), out)?;
        }
    } else if ty.is_symlink() {
        let target = fs::read_link(path)?;
        let bytes = target.as_os_str().as_bytes();
        out.write_all(b"l")?;
        out.write_all(&(bytes.len() as u64).to_be_bytes())?;
        out.write_all(bytes)?;
    } else {
        return Err(Error::Archive(format!(
            "unsupported file type: {}",
            path.display()
        )));
    }
    Ok(())
}

/// The content hash of the tree at `path` (hex SHA-256 of its stream).
pub fn tree_hash(path: &Path) -> Result<String> {
    let mut hasher = HashWriter(Sha256::new());
    write_tree(path, &mut hasher)?;
    Ok(hex(&hasher.0.finalize()))
}

struct HashWriter(Sha256);

impl Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A reader that hashes everything read through it.
struct HashReader<R> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> Read for HashReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

/// Unpack a canonical stream from `input` into `dest`, which must not
/// exist, and return its content hash. The stream must be canonical:
/// entries strictly sorted (so no duplicates), names without `/` or NUL
/// and not `.` or `..`, nothing after the root item. Files are created
/// with mode 0755 or 0644 by their executable flag.
pub fn unpack(input: impl Read, dest: &Path) -> Result<String> {
    let mut reader = HashReader {
        inner: input,
        hasher: Sha256::new(),
    };
    let mut magic = [0u8; MAGIC.len()];
    read_exact(&mut reader, &mut magic)?;
    if magic != MAGIC {
        return Err(Error::Archive("not a ruix-tree-v1 stream".into()));
    }
    if fs::symlink_metadata(dest).is_ok() {
        return Err(Error::Archive(format!("{} already exists", dest.display())));
    }
    read_item(&mut reader, dest, 0)?;
    let mut extra = [0u8; 1];
    if reader.read(&mut extra)? != 0 {
        return Err(Error::Archive("trailing data after the root item".into()));
    }
    Ok(hex(&reader.hasher.finalize()))
}

fn read_exact(r: &mut impl Read, buf: &mut [u8]) -> Result<()> {
    r.read_exact(buf).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => Error::Archive("truncated stream".into()),
        _ => Error::Io(e),
    })
}

fn read_u64(r: &mut impl Read) -> Result<u64> {
    let mut b = [0u8; 8];
    read_exact(r, &mut b)?;
    Ok(u64::from_be_bytes(b))
}

/// Read `len` bytes, refusing lengths above `max` before allocating.
fn read_bytes(r: &mut impl Read, len: u64, max: u64, what: &str) -> Result<Vec<u8>> {
    if len > max {
        return Err(Error::Archive(format!("{what} too long ({len} bytes)")));
    }
    let mut buf = vec![0u8; len as usize];
    read_exact(r, &mut buf)?;
    Ok(buf)
}

fn read_item(r: &mut impl Read, path: &Path, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Error::Archive("directories nested too deeply".into()));
    }
    let mut tag = [0u8; 1];
    read_exact(r, &mut tag)?;
    match tag[0] {
        b'f' => {
            let mut exec = [0u8; 1];
            read_exact(r, &mut exec)?;
            if exec[0] > 1 {
                return Err(Error::Archive("invalid executable flag".into()));
            }
            let len = read_u64(r)?;
            let mut file = File::create(path)?;
            let copied = io::copy(&mut r.take(len), &mut file)?;
            if copied != len {
                return Err(Error::Archive("truncated stream".into()));
            }
            file.sync_all()?;
            let mode = if exec[0] == 1 { 0o755 } else { 0o644 };
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
        b'd' => {
            fs::create_dir(path)?;
            let count = read_u64(r)?;
            let mut previous: Option<Vec<u8>> = None;
            for _ in 0..count {
                let len = read_u64(r)?;
                let name = read_bytes(r, len, 255, "entry name")?;
                check_name(&name)?;
                if previous.as_ref().is_some_and(|p| *p >= name) {
                    return Err(Error::Archive("entries not strictly sorted".into()));
                }
                read_item(r, &path.join(OsStr::from_bytes(&name)), depth + 1)?;
                previous = Some(name);
            }
        }
        b'l' => {
            let len = read_u64(r)?;
            let target = read_bytes(r, len, 4096, "symlink target")?;
            if target.is_empty() || target.contains(&0) {
                return Err(Error::Archive("invalid symlink target".into()));
            }
            symlink(OsStr::from_bytes(&target), path)?;
        }
        other => {
            return Err(Error::Archive(format!("unknown item tag {other:#04x}")));
        }
    }
    Ok(())
}

fn check_name(name: &[u8]) -> Result<()> {
    if name.is_empty() || name == b"." || name == b".." || name.contains(&b'/') || name.contains(&0)
    {
        return Err(Error::Archive(format!(
            "invalid entry name {:?}",
            String::from_utf8_lossy(name)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(root: &Path) {
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin/tool"), b"#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("README"), b"text").unwrap();
        fs::create_dir(root.join("empty")).unwrap();
        symlink("bin/tool", root.join("link")).unwrap();
    }

    fn stream(path: &Path) -> Vec<u8> {
        let mut out = Vec::new();
        write_tree(path, &mut out).unwrap();
        out
    }

    #[test]
    fn round_trip_preserves_the_tree_and_its_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        sample(&src);
        let bytes = stream(&src);
        let dest = tmp.path().join("dest");
        let hash = unpack(&bytes[..], &dest).unwrap();
        assert_eq!(hash, tree_hash(&src).unwrap());
        assert_eq!(hash, tree_hash(&dest).unwrap());
        assert_eq!(stream(&dest), bytes);
        assert_eq!(
            fs::read_link(dest.join("link")).unwrap(),
            Path::new("bin/tool")
        );
        let mode = fs::metadata(dest.join("bin/tool"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    #[test]
    fn a_single_file_output_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("file");
        fs::write(&src, b"contents").unwrap();
        let dest = tmp.path().join("dest");
        assert_eq!(
            unpack(&stream(&src)[..], &dest).unwrap(),
            tree_hash(&src).unwrap()
        );
        assert_eq!(fs::read(&dest).unwrap(), b"contents");
    }

    /// Hand-built stream for a directory with the given (name, item bytes).
    fn dir_stream(entries: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
        let mut s = MAGIC.to_vec();
        s.push(b'd');
        s.extend((entries.len() as u64).to_be_bytes());
        for (name, item) in entries {
            s.extend((name.len() as u64).to_be_bytes());
            s.extend(*name);
            s.extend(item);
        }
        s
    }

    fn file_item(contents: &[u8]) -> Vec<u8> {
        let mut s = vec![b'f', 0];
        s.extend((contents.len() as u64).to_be_bytes());
        s.extend(contents);
        s
    }

    fn rejects(bytes: &[u8], message: &str) {
        let tmp = tempfile::tempdir().unwrap();
        let err = unpack(bytes, &tmp.path().join("dest"))
            .unwrap_err()
            .to_string();
        assert!(err.contains(message), "{err}");
    }

    #[test]
    fn path_traversal_names_are_refused() {
        for name in [&b".."[..], b".", b"a/b", b"", b"a\0b"] {
            rejects(
                &dir_stream(&[(name, file_item(b"x"))]),
                "invalid entry name",
            );
        }
    }

    #[test]
    fn unsorted_or_duplicate_entries_are_refused() {
        let unsorted = dir_stream(&[(b"b", file_item(b"")), (b"a", file_item(b""))]);
        rejects(&unsorted, "not strictly sorted");
        let duplicate = dir_stream(&[(b"a", file_item(b"")), (b"a", file_item(b""))]);
        rejects(&duplicate, "not strictly sorted");
    }

    #[test]
    fn truncated_trailing_and_foreign_streams_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        sample(&src);
        let bytes = stream(&src);
        rejects(&bytes[..bytes.len() - 3], "truncated");
        let mut trailing = bytes.clone();
        trailing.push(0);
        rejects(&trailing, "trailing data");
        rejects(b"something else entirely", "not a ruix-tree-v1 stream");
    }

    #[test]
    fn an_existing_destination_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        sample(&src);
        let err = unpack(&stream(&src)[..], tmp.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn the_stream_format_is_stable() {
        // Pins the format: an empty directory and a one-byte file.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a"), b"x").unwrap();
        fs::set_permissions(dir.join("a"), fs::Permissions::from_mode(0o644)).unwrap();
        let mut expected = MAGIC.to_vec();
        expected.extend(b"d");
        expected.extend(1u64.to_be_bytes());
        expected.extend(1u64.to_be_bytes());
        expected.extend(b"a");
        expected.extend(file_item(b"x"));
        assert_eq!(stream(&dir), expected);
    }
}

//! Compressed, split archives, and the verified restore of an output.
//!
//! `pack` writes an output's canonical stream through zstd into parts of
//! at most `part_size` bytes, each stored under its own SHA-256 (so parts
//! are content-addressed and can be shared and re-uploaded idempotently).
//! `restore` checks an info document's signature, then streams the parts
//! (checking each one's size and hash) through zstd into `archive::unpack`,
//! and finally compares the content hash with the signed one; on any
//! failure the partly unpacked output is removed.

use crate::archive::{self, unpack};
use crate::info::{Info, Part};
use crate::keys::PublicKey;
use crate::{Error, Result, hex};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// GitHub release assets must be under 2 GiB; stay well below.
pub const DEFAULT_PART_SIZE: u64 = 1 << 30;

/// zstd level for archives: a balance of size and CI time.
pub const ZSTD_LEVEL: i32 = 19;

pub struct Packed {
    pub content_hash: String,
    pub archive_size: u64,
    pub parts: Vec<Part>,
}

/// Splits what is written into content-addressed part files in `dir`.
struct PartWriter {
    dir: PathBuf,
    part_size: u64,
    current: Option<(File, PathBuf, Sha256, u64)>,
    parts: Vec<Part>,
    serial: u64,
}

impl PartWriter {
    fn finish_part(&mut self) -> io::Result<()> {
        if let Some((file, tmp, hasher, size)) = self.current.take() {
            file.sync_all()?;
            let sha256 = hex(&hasher.finalize());
            let dest = self.dir.join(&sha256);
            if dest.exists() {
                fs::remove_file(&tmp)?;
            } else {
                fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644))?;
                fs::rename(&tmp, &dest)?;
            }
            self.parts.push(Part { sha256, size });
        }
        Ok(())
    }
}

impl Write for PartWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.current.as_ref().is_some_and(|c| c.3 >= self.part_size) {
            self.finish_part()?;
        }
        if self.current.is_none() {
            self.serial += 1;
            let tmp = self
                .dir
                .join(format!(".part-{}-{}", std::process::id(), self.serial));
            self.current = Some((File::create(&tmp)?, tmp, Sha256::new(), 0));
        }
        let (file, _, hasher, size) = self.current.as_mut().unwrap();
        let room = (self.part_size - *size) as usize;
        let n = buf.len().min(room);
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        *size += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes to two writers (the archive and a hasher).
struct Tee<A, B>(A, B);

impl<A: Write, B: Write> Write for Tee<A, B> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write_all(buf)?;
        self.1.write_all(buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()?;
        self.1.flush()
    }
}

struct HashSink(Sha256);

impl Write for HashSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Archive the output at `path` into parts in `dir`.
pub fn pack(path: &Path, dir: &Path, part_size: u64) -> Result<Packed> {
    if part_size == 0 {
        return Err(Error::Archive("part size must be positive".into()));
    }
    fs::create_dir_all(dir)?;
    let parts = PartWriter {
        dir: dir.to_path_buf(),
        part_size,
        current: None,
        parts: Vec::new(),
        serial: 0,
    };
    let mut encoder = zstd::Encoder::new(parts, ZSTD_LEVEL)?;
    encoder.include_checksum(true)?;
    // Level 19 is slow on one core; the compressed bytes may depend on the
    // thread count, but outputs are identified by their uncompressed
    // stream's hash and parts by their own, so any frame is valid.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    encoder.multithread(u32::try_from(threads).unwrap_or(1))?;
    let mut tee = Tee(encoder, HashSink(Sha256::new()));
    archive::write_tree(path, &mut tee)?;
    let Tee(encoder, HashSink(hasher)) = tee;
    let mut parts = encoder.finish()?;
    parts.finish_part()?;
    let archive_size = parts.parts.iter().map(|p| p.size).sum();
    Ok(Packed {
        content_hash: hex(&hasher.finalize()),
        archive_size,
        parts: parts.parts,
    })
}

/// Reads the parts in order, failing on a part with the wrong size or hash.
struct VerifiedParts<R> {
    parts: std::vec::IntoIter<(R, Part)>,
    current: Option<(R, Part, Sha256, u64)>,
}

impl<R: Read> Read for VerifiedParts<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.current.is_none() {
                match self.parts.next() {
                    Some((r, part)) => self.current = Some((r, part, Sha256::new(), 0)),
                    None => return Ok(0),
                }
            }
            let (reader, part, hasher, size) = self.current.as_mut().unwrap();
            let want = (part.size - *size).min(buf.len() as u64) as usize;
            let n = if want == 0 {
                0
            } else {
                reader.read(&mut buf[..want])?
            };
            if n > 0 {
                hasher.update(&buf[..n]);
                *size += n as u64;
                return Ok(n);
            }
            // This part is at its recorded size, or its reader ended early.
            let mut extra = [0u8; 1];
            let (mut reader, part, hasher, size) = self.current.take().unwrap();
            let longer = size == part.size && reader.read(&mut extra)? != 0;
            let actual = hex(&hasher.finalize());
            if size != part.size || longer || actual != part.sha256 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "archive part {} does not match its recorded size or hash",
                        part.sha256
                    ),
                ));
            }
        }
    }
}

/// Restore the output `info` describes into `dest` from its parts (in
/// `info.parts` order, one reader each), after checking that a trusted key
/// signed `info`. Returns the verified content hash.
pub fn restore<R: Read>(
    info: &Info,
    trusted: &[PublicKey],
    parts: Vec<R>,
    dest: &Path,
) -> Result<String> {
    info.verify(trusted)?;
    if info.compression != "zstd" {
        return Err(Error::Info(format!(
            "unsupported compression {}",
            info.compression
        )));
    }
    if parts.len() != info.parts.len() {
        return Err(Error::Info("wrong number of archive parts".into()));
    }
    let reader = VerifiedParts {
        parts: parts
            .into_iter()
            .zip(info.parts.iter().cloned())
            .collect::<Vec<_>>()
            .into_iter(),
        current: None,
    };
    let result = (|| {
        let mut decoder = zstd::Decoder::new(reader)?;
        let hash = unpack(&mut decoder, dest)?;
        // Read to the end, so the last part's size and hash are checked
        // even when the zstd frame ends before the input does.
        let mut tail = Vec::new();
        decoder.finish().read_to_end(&mut tail)?;
        if !tail.is_empty() {
            return Err(Error::Archive("data after the compressed archive".into()));
        }
        if hash != info.content_hash {
            return Err(Error::HashMismatch {
                what: info.path.clone(),
                expected: info.content_hash.clone(),
                actual: hash,
            });
        }
        Ok(hash)
    })();
    if result.is_err() {
        remove_tree(dest);
    }
    result
}

fn remove_tree(path: &Path) {
    // Unpacked files may be read-only; make them writable to remove them.
    fn writable(path: &Path) {
        if let Ok(m) = fs::symlink_metadata(path) {
            if m.is_dir() {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
                if let Ok(entries) = fs::read_dir(path) {
                    for e in entries.flatten() {
                        writable(&e.path());
                    }
                }
            }
        }
    }
    writable(path);
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::SecretKey;

    /// An output with incompressible data, so small part sizes split it.
    fn sample(root: &Path) {
        fs::create_dir_all(root.join("lib")).unwrap();
        let mut noise = Vec::new();
        let mut x: u64 = 0x9e3779b97f4a7c15;
        for _ in 0..20_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            noise.push(x as u8);
        }
        fs::write(root.join("lib/data"), &noise).unwrap();
        fs::write(root.join("note"), b"hello").unwrap();
    }

    fn published(tmp: &Path, part_size: u64, key: &SecretKey) -> (Info, PathBuf) {
        let src = tmp.join("src");
        sample(&src);
        let dir = tmp.join("parts");
        let packed = pack(&src, &dir, part_size).unwrap();
        assert_eq!(packed.content_hash, archive::tree_hash(&src).unwrap());
        let mut info = Info {
            path: "/ruix/store/k-sample-out".into(),
            derivation: "k".into(),
            output: "out".into(),
            content_hash: packed.content_hash,
            references: vec![],
            compression: "zstd".into(),
            archive_size: packed.archive_size,
            parts: packed.parts,
            signatures: vec![],
        };
        info.sign(key).unwrap();
        (info, dir)
    }

    fn readers(info: &Info, dir: &Path) -> Vec<File> {
        info.parts
            .iter()
            .map(|p| File::open(dir.join(&p.sha256)).unwrap())
            .collect()
    }

    #[test]
    fn a_split_archive_restores_to_the_same_content_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let key = SecretKey::generate("ci").unwrap();
        let (info, dir) = published(tmp.path(), 4096, &key);
        assert!(info.parts.len() > 1, "expected several parts");
        assert!(info.parts.iter().all(|p| p.size <= 4096));
        let dest = tmp.path().join("dest");
        let hash = restore(&info, &[key.public()], readers(&info, &dir), &dest).unwrap();
        assert_eq!(hash, info.content_hash);
        assert_eq!(archive::tree_hash(&dest).unwrap(), info.content_hash);
    }

    #[test]
    fn an_untrusted_signature_is_refused_before_reading_parts() {
        let tmp = tempfile::tempdir().unwrap();
        let key = SecretKey::generate("ci").unwrap();
        let other = SecretKey::generate("ci").unwrap();
        let (info, dir) = published(tmp.path(), DEFAULT_PART_SIZE, &key);
        let dest = tmp.path().join("dest");
        let err = restore(&info, &[other.public()], readers(&info, &dir), &dest);
        assert!(matches!(err, Err(Error::Untrusted)));
        assert!(!dest.exists());
    }

    #[test]
    fn a_tampered_part_is_refused_and_nothing_is_left() {
        let tmp = tempfile::tempdir().unwrap();
        let key = SecretKey::generate("ci").unwrap();
        let (info, dir) = published(tmp.path(), 4096, &key);
        let victim = dir.join(&info.parts[1].sha256);
        let mut bytes = fs::read(&victim).unwrap();
        bytes[100] ^= 0xff;
        fs::write(&victim, bytes).unwrap();
        let dest = tmp.path().join("dest");
        let err = restore(&info, &[key.public()], readers(&info, &dir), &dest)
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not match"), "{err}");
        assert!(!dest.exists());
    }

    #[test]
    fn a_truncated_part_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let key = SecretKey::generate("ci").unwrap();
        let (info, dir) = published(tmp.path(), 4096, &key);
        let victim = dir.join(&info.parts[0].sha256);
        let bytes = fs::read(&victim).unwrap();
        fs::write(&victim, &bytes[..bytes.len() - 1]).unwrap();
        let dest = tmp.path().join("dest");
        assert!(restore(&info, &[key.public()], readers(&info, &dir), &dest).is_err());
        assert!(!dest.exists());
    }

    #[test]
    fn a_signed_but_wrong_content_hash_is_refused() {
        // A correctly signed document whose content hash does not match
        // its archive (a signing mistake) still fails.
        let tmp = tempfile::tempdir().unwrap();
        let key = SecretKey::generate("ci").unwrap();
        let (mut info, dir) = published(tmp.path(), DEFAULT_PART_SIZE, &key);
        info.content_hash = "0".repeat(64);
        info.signatures.clear();
        info.sign(&key).unwrap();
        let dest = tmp.path().join("dest");
        let err = restore(&info, &[key.public()], readers(&info, &dir), &dest);
        assert!(matches!(err, Err(Error::HashMismatch { .. })));
        assert!(!dest.exists());
    }

    #[test]
    fn identical_outputs_pack_to_identical_parts() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        sample(&a);
        sample(&b);
        let pa = pack(&a, &tmp.path().join("pa"), 4096).unwrap();
        let pb = pack(&b, &tmp.path().join("pb"), 4096).unwrap();
        assert_eq!(pa.parts, pb.parts);
    }
}

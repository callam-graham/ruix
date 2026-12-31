// Disposable, private directories. The witness simulates a separately
// current authority. Restoring both files together is outside this model.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

// A parallel test can spawn a process between opening and closing the
// directory. Explicit unlock avoids waiting for its inherited fd to close
// on exec. Only a successful lock acquisition constructs this guard.
pub(super) struct DirectoryLock(File);
impl DirectoryLock {
    pub(super) fn acquire(dir: &Path) -> io::Result<Self> {
        let file = File::open(dir)?;
        file.try_lock()?;
        Ok(Self(file))
    }
}
impl Drop for DirectoryLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) struct Counter {
    dir: PathBuf,
    witness: PathBuf,
    _owner: DirectoryLock,
}

#[derive(PartialEq, Clone, Copy)]
enum Stop {
    Never,
    Partial,
    Synced,
    Renamed,
    Witness,
}

impl Counter {
    pub fn provision(dir: &Path, witness: &Path) -> io::Result<()> {
        fs::create_dir(dir)?;
        fs::create_dir(witness)?;
        for d in [dir, witness] {
            Self::replace(d, 0, Stop::Never)?;
            File::open(d.parent().unwrap())?.sync_all()?;
        }
        Ok(())
    }
    pub fn open(dir: &Path, witness: &Path) -> io::Result<Self> {
        let owner = DirectoryLock::acquire(dir)?;
        let this = Self {
            dir: dir.into(),
            witness: witness.into(),
            _owner: owner,
        };
        this.floor()?;
        Ok(this)
    }
    pub fn floor(&self) -> io::Result<u64> {
        fn read(d: &Path) -> io::Result<u64> {
            let mut bytes = [0; 8];
            let mut file = File::open(d.join("floor"))?;
            file.read_exact(&mut bytes)?;
            if file.read(&mut [0])? != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(u64::from_be_bytes(bytes))
        }
        let n = read(&self.dir)?;
        super::decisions::recover(n, read(&self.witness)?)
            .ok_or_else(|| io::ErrorKind::InvalidData.into())
    }
    fn replace(d: &Path, n: u64, stop: Stop) -> io::Result<()> {
        let tmp = d.join("pending");
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let bytes = n.to_be_bytes();
        f.write_all(&bytes[..4])?;
        if stop == Stop::Partial {
            return Err(io::ErrorKind::Interrupted.into());
        }
        f.write_all(&bytes[4..])?;
        f.sync_all()?;
        if stop == Stop::Synced {
            return Err(io::ErrorKind::Interrupted.into());
        }
        fs::rename(tmp, d.join("floor"))?;
        if stop == Stop::Renamed {
            return Err(io::ErrorKind::Interrupted.into());
        }
        File::open(d)?.sync_all()
    }
    fn update(&self, n: u64, stop: Stop) -> io::Result<()> {
        if !super::decisions::advance_floor(self.floor()?, n) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Self::replace(&self.witness, n, Stop::Never)?;
        if stop == Stop::Witness {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Self::replace(&self.dir, n, stop)
    }
    pub fn reserve(&self) -> io::Result<u64> {
        let n = self
            .floor()?
            .checked_add(1)
            .ok_or(io::ErrorKind::InvalidData)?;
        self.commit(n)?;
        Ok(n)
    }
    pub fn commit(&self, n: u64) -> io::Result<()> {
        self.update(n, Stop::Never)
    }
}

pub(super) struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new() -> Self {
        let mut id = [0; 16];
        getrandom::fill(&mut id).unwrap();
        let dir = std::env::temp_dir().join(format!("ruix-draft-{:x}", u128::from_be_bytes(id)));
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn restart_interrupt_and_rollback() {
    for stop in [
        Stop::Witness,
        Stop::Partial,
        Stop::Synced,
        Stop::Renamed,
        Stop::Never,
    ] {
        let root = Scratch::new();
        let (d, w) = (root.0.join("client"), root.0.join("authority"));
        Counter::provision(&d, &w).unwrap();
        let c = Counter::open(&d, &w).unwrap();
        assert!(Counter::open(&d, &w).is_err());
        assert_eq!(c.reserve().unwrap(), 1);
        assert_eq!(c.update(2, stop).is_ok(), stop == Stop::Never);
        drop(c);
        let recovered = Counter::open(&d, &w);
        if matches!(stop, Stop::Partial | Stop::Synced | Stop::Witness) {
            assert!(recovered.is_err());
            continue;
        }
        let c = recovered.unwrap();
        assert!(c.commit(2).is_err());
        assert_eq!(c.reserve().unwrap(), 3);
        c.commit(u64::MAX).unwrap();
        assert!(c.reserve().is_err());
        drop(c);
        for data in [&1u64.to_be_bytes()[..], &[0; 4], &[0; 9]] {
            fs::write(d.join("floor"), data).unwrap();
            assert!(Counter::open(&d, &w).is_err());
        }
        fs::remove_file(w.join("floor")).unwrap();
        assert!(Counter::open(&d, &w).is_err());
    }
}

// One synthetic installation. The witness must remain current independently.
// A policy denial returns false. Any uncertain I/O invalidates the owner.
use super::{Id, Ledger};
use crate::handshake::counter::{DirectoryLock, Scratch};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq)]
struct Binding {
    grant: [u8; 16],
    generation: u64,
}
#[derive(Clone)]
struct Snapshot<const N: usize> {
    binding: Binding,
    active: bool,
    ledger: Ledger<N>,
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
impl<const N: usize> Snapshot<N> {
    fn encode(&self) -> Vec<u8> {
        let mut out = b"RXL1".to_vec();
        out.extend(self.binding.grant);
        out.extend(self.binding.generation.to_be_bytes());
        out.push(self.active.into());
        for id in &self.ledger.spent {
            out.extend(id);
        }
        out
    }
    fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() < 29 || &data[..4] != b"RXL1" || data[28] > 1 {
            return Err(invalid());
        }
        let binding = Binding {
            grant: data[4..20].try_into().unwrap(),
            generation: u64::from_be_bytes(data[20..28].try_into().unwrap()),
        };
        let (ids, tail) = data[29..].as_chunks::<32>();
        if binding.generation == 0
            || !tail.is_empty()
            || ids.len() > N
            || ids.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(invalid());
        }
        Ok(Self {
            binding,
            active: data[28] != 0,
            ledger: Ledger {
                spent: ids.iter().copied().collect(),
            },
        })
    }
}
fn replace(dir: &Path, data: &[u8]) -> io::Result<()> {
    let pending = dir.join("pending");
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&pending)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(pending, dir.join("current"))?;
    File::open(dir)?.sync_all()
}
fn read(dir: &Path, max: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(dir.join("current"))?
        .take(max as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > max {
        return Err(invalid());
    }
    Ok(data)
}

struct Store<const N: usize> {
    root: PathBuf,
    authority: PathBuf,
    _witness_owner: DirectoryLock,
    _owner: DirectoryLock,
    live: Option<Snapshot<N>>,
}
impl<const N: usize> Store<N> {
    fn provision(root: &Path, binding: Binding) -> io::Result<()> {
        Self::provision_with(root, root, binding)
    }
    fn provision_with(root: &Path, independent: &Path, binding: Binding) -> io::Result<()> {
        if binding.generation == 0 {
            return Err(invalid());
        }
        let data = Snapshot::<N> {
            binding,
            active: true,
            ledger: Ledger::default(),
        }
        .encode();
        let local = root.join("sessions");
        let witness = independent.join("authority");
        fs::create_dir(&local)?;
        fs::create_dir(&witness)?;
        replace(&witness, &Sha256::digest(&data))?;
        replace(&local, &data)?;
        File::open(independent)?.sync_all()?;
        File::open(root)?.sync_all()
    }
    fn open(root: &Path) -> io::Result<Self> {
        Self::open_with(root, root)
    }
    fn open_with(root: &Path, independent: &Path) -> io::Result<Self> {
        let authority = independent.join("authority");
        let witness_owner = DirectoryLock::acquire(&authority)?;
        let owner = DirectoryLock::acquire(root)?;
        if root.join("sessions/pending").try_exists()? || authority.join("pending").try_exists()? {
            return Err(invalid());
        }
        let data = read(&root.join("sessions"), 29 + 32 * N)?;
        if Sha256::digest(&data)[..] != read(&authority, 32)? {
            return Err(invalid());
        }
        Ok(Self {
            root: root.into(),
            authority,
            _witness_owner: witness_owner,
            _owner: owner,
            live: Some(Snapshot::decode(&data)?),
        })
    }
    fn save(&mut self, next: Snapshot<N>) -> io::Result<bool> {
        self.live = None;
        let data = next.encode();
        replace(&self.authority, &Sha256::digest(&data))?;
        replace(&self.root.join("sessions"), &data)?;
        self.live = Some(next);
        Ok(true)
    }
    fn admit(&mut self, binding: Binding, id: Id, authenticated: bool) -> io::Result<bool> {
        let live = self.live.as_ref().ok_or_else(invalid)?;
        if !super::eligible(
            authenticated,
            live.active && binding == live.binding,
            live.ledger.spent.contains(&id),
            live.ledger.spent.len(),
            N,
        ) {
            return Ok(false);
        }
        let mut next = live.clone();
        next.ledger.spent.insert(id);
        self.save(next)
    }
    fn revoke(&mut self) -> io::Result<bool> {
        let mut next = self.live.as_ref().ok_or_else(invalid)?.clone();
        next.active = false;
        self.save(next)
    }
    // Offline administrator only. Credential material stays outside the ledger.
    fn rotate(&mut self, binding: Binding) -> io::Result<bool> {
        let old = self.live.as_ref().ok_or_else(invalid)?;
        if old.active
            || binding.grant == old.binding.grant
            || binding.generation <= old.binding.generation
        {
            return Ok(false);
        }
        self.save(Snapshot {
            binding,
            active: true,
            ledger: Ledger::default(),
        })
    }
}

const OLD: Binding = Binding {
    grant: [7; 16],
    generation: 1,
};
const NEW: Binding = Binding {
    grant: [8; 16],
    generation: 2,
};
#[test]
fn restart_capacity_revocation_rotation() {
    let root = Scratch::new();
    let path = &root.0;
    Store::<2>::provision(path, OLD).unwrap();
    let open = || Store::<2>::open(path);
    let mut s = open().unwrap();
    assert!(open().is_err());
    assert!(!s.admit(OLD, [1; 32], false).unwrap());
    assert!(s.admit(OLD, [1; 32], true).unwrap());
    drop(s);
    let mut s = open().unwrap();
    assert!(!s.admit(OLD, [1; 32], true).unwrap());
    assert!(s.admit(OLD, [2; 32], true).unwrap());
    assert!(!s.admit(OLD, [3; 32], true).unwrap());
    assert!(!s.rotate(NEW).unwrap());
    s.revoke().unwrap();
    drop(s);
    let mut s = open().unwrap();
    assert!(!s.live.as_ref().unwrap().active);
    assert!(
        !s.rotate(Binding {
            generation: 1,
            ..NEW
        })
        .unwrap()
    );
    assert!(
        !s.rotate(Binding {
            grant: OLD.grant,
            ..NEW
        })
        .unwrap()
    );
    assert!(s.rotate(NEW).unwrap());
    drop(s);
    let mut s = open().unwrap();
    assert!(!s.admit(OLD, [3; 32], true).unwrap());
    assert!(s.admit(NEW, [1; 32], true).unwrap());
}
#[test]
fn stale_or_interrupted_state_stays_closed() {
    for interrupted in [true, false] {
        let root = Scratch::new();
        let path = &root.0;
        Store::<2>::provision(path, OLD).unwrap();
        let file = path.join("sessions/current");
        let old = fs::read(&file).unwrap();
        let mut s = Store::<2>::open(path).unwrap();
        if interrupted {
            // Force local create_new failure after durable witness replacement.
            fs::write(path.join("sessions/pending"), [0; 3]).unwrap();
            assert!(s.admit(OLD, [4; 32], true).is_err());
            assert!(s.admit(OLD, [5; 32], true).is_err());
        } else {
            s.admit(OLD, [4; 32], true).unwrap();
            fs::write(file, old).unwrap();
        }
        drop(s);
        assert!(Store::<2>::open(path).is_err());
    }
}

#[test]
fn random_opening_replay_after_restart() {
    use crate::handshake::{Fault, RandomOpening, Run, profile};
    let root = Scratch::new();
    let binding = Binding {
        grant: [4; 16],
        generation: 1,
    };
    Store::<2>::provision(&root.0, binding).unwrap();
    let mut id = [0; 32];
    getrandom::fill(&mut id).unwrap();
    // Reproduce the identical opening with fixed fixture coins each time.
    for expected in [7, 4] {
        let mut store = Store::<2>::open(&root.0).unwrap();
        let mut draws = 0;
        let result = profile(
            Fault::None,
            |buf| {
                draws += 1;
                buf.fill(draws);
                Ok(())
            },
            &mut Run {
                observer: &mut |_, _| {},
                route: None,
            },
            Some(RandomOpening {
                id,
                commit: &mut |n| store.admit(binding, n, true).unwrap(),
            }),
        );
        assert_eq!(result.is_ok(), expected == 7);
        assert_eq!(draws, expected);
    }
}

#[cfg(target_os = "linux")]
pub(in crate::handshake) fn laboratory_ledger(root: &Path) -> impl FnMut(Id) -> bool {
    let binding = Binding {
        grant: [4; 16],
        generation: 1,
    };
    Store::<8>::provision(root, binding).unwrap();
    let mut store = Store::<8>::open(root).unwrap();
    move |id| store.admit(binding, id, true).unwrap_or(false)
}

const FIXTURE: Binding = Binding {
    grant: [4; 16],
    generation: 1,
};

/// The single event-loop owner serializes admission, revocation and dispatch.
pub(in crate::handshake) struct Owner {
    store: Store<8>,
    _sessions: Scratch,
    _witness: Scratch,
}
impl Owner {
    pub(in crate::handshake) fn new() -> io::Result<Self> {
        let sessions = Scratch::new();
        let witness = Scratch::new();
        Store::<8>::provision_with(&sessions.0, &witness.0, FIXTURE)?;
        Ok(Self {
            store: Store::open_with(&sessions.0, &witness.0)?,
            _sessions: sessions,
            _witness: witness,
        })
    }
    pub(in crate::handshake) fn current(&self) -> bool {
        self.store
            .live
            .as_ref()
            .is_some_and(|s| s.binding == FIXTURE && s.active)
    }
    pub(in crate::handshake) fn commit(&mut self, id: Id) -> bool {
        self.store.admit(FIXTURE, id, true).unwrap_or(false)
    }
    pub(in crate::handshake) fn revoke(&mut self) -> io::Result<()> {
        self.store.revoke().map(|_| ())
    }
}

#[test]
fn restart_in_fresh_processes() {
    use crate::handshake::{Zeroizing, second};
    use std::process::Command;
    // Re-enter only this test in a fresh process for each owner.
    if let Ok(op) = std::env::var("RUIX_FIXTURE_OPERATION") {
        let local = PathBuf::from(std::env::var_os("RUIX_FIXTURE_LOCAL").unwrap());
        let witness = PathBuf::from(std::env::var_os("RUIX_FIXTURE_WITNESS").unwrap());
        let store = Store::<8>::open_with(&local, &witness);
        if op == "refuse" {
            assert!(store.is_err());
            return;
        }
        let mut store = store.unwrap();
        if op == "revoke" {
            store.revoke().unwrap();
            return;
        }
        let key = Zeroizing::new([42; 32]);
        let mut m1 = [0; 1251];
        m1[..3].copy_from_slice(&[1, 4, 224]);
        let id = if op == "revoked" { [2; 32] } else { [1; 32] };
        let pair = second::packets(&key, id, &m1);
        let result = second::admit(&key, &pair, |n| store.admit(FIXTURE, n, true).unwrap());
        assert_eq!(result.is_ok(), op == "first");
        if op == "first" {
            // Exit after durable admission, before any reply or normal teardown.
            std::process::exit(73);
        }
        return;
    }
    let local = Scratch::new();
    let witness = Scratch::new();
    let run = |op: &str| {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env("RUIX_FIXTURE_OPERATION", op)
            .env("RUIX_FIXTURE_LOCAL", &local.0)
            .env("RUIX_FIXTURE_WITNESS", &witness.0)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if op == "first" { 73 } else { 0 }),
            "{output:?}"
        );
        if op != "first" {
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    };
    Store::<8>::provision_with(&local.0, &witness.0, FIXTURE).unwrap();
    let file = local.0.join("sessions/current");
    let old = fs::read(&file).unwrap();
    run("first");
    run("replay");
    let saved = fs::read(&file).unwrap();
    fs::write(&file, old).unwrap();
    run("refuse");
    replace(&local.0.join("sessions"), &saved).unwrap();
    run("replay");
    run("revoke");
    run("revoked");
    fs::write(&file, saved).unwrap();
    run("refuse");
}

#[test]
fn uncertain_revocation_disables_live_owner() {
    for local in [true, false] {
        let mut owner = Owner::new().unwrap();
        assert!(owner.commit([1; 32]));
        let path = if local {
            owner.store.root.join("sessions")
        } else {
            owner.store.authority.clone()
        };
        fs::write(path.join("pending"), [0]).unwrap();
        assert!(owner.revoke().is_err());
        assert!(!owner.current());
        assert!(!owner.commit([2; 32]));
        let Owner {
            store,
            _sessions,
            _witness,
        } = owner;
        drop(store);
        assert!(Store::<8>::open_with(&_sessions.0, &_witness.0).is_err());
    }
}

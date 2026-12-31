// One authoritative database on the witness side. The gateway only restores
// policy and credentials. No network listener or production provisioning.
use super::super::{
    counter::{DirectoryLock, Scratch},
    second,
};
use ruix_connect::{Authority, Credential, Identity, Installation, Policy, PolicyHead, Registry};
use std::{fs::File, io, path::Path};
use std::{sync::mpsc, thread};
use surrealkv::{Durability, Transaction, TreeBuilder};
use zeroize::Zeroizing;

const HEAD: &[u8] = b"policy/v1";
const LIMIT: &[u8] = b"limit/v1";
// Counts and spent keys are fixed-width (40 and 72 bytes respectively).
enum Request {
    Current,
    Advance(PolicyHead, PolicyHead),
    Consume(PolicyHead, [u8; 72]),
}
type Reply = io::Result<(PolicyHead, bool)>;
struct Witness {
    sender: Option<tokio::sync::mpsc::Sender<(Request, mpsc::SyncSender<Reply>)>>,
    worker: Option<thread::JoinHandle<()>>,
    _lock: DirectoryLock,
}

impl Drop for Witness {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn encode(head: PolicyHead) -> [u8; 40] {
    let mut out = [0; 40];
    out[..8].copy_from_slice(&head.revision.to_be_bytes());
    out[8..].copy_from_slice(&head.digest);
    out
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn head(tx: &Transaction) -> io::Result<PolicyHead> {
    let raw = tx
        .get(HEAD)
        .map_err(io::Error::other)?
        .ok_or_else(invalid)?;
    let bytes: &[u8; 40] = raw.as_slice().try_into().map_err(|_| invalid())?;
    Ok(PolicyHead {
        revision: u64::from_be_bytes(bytes[..8].try_into().unwrap()),
        digest: bytes[8..].try_into().unwrap(),
    })
}
fn number(tx: &Transaction, key: &[u8]) -> io::Result<Option<u64>> {
    tx.get(key)
        .map_err(io::Error::other)?
        .map(|v| {
            v.as_slice()
                .try_into()
                .map(u64::from_be_bytes)
                .map_err(|_| invalid())
        })
        .transpose()
}

async fn apply(mut tx: Transaction, request: Request) -> Reply {
    let current = head(&tx)?;
    let limit = number(&tx, LIMIT)?.filter(|n| *n > 0).ok_or_else(invalid)?;
    match request {
        Request::Current => return Ok((current, true)),
        Request::Advance(previous, next) => {
            if previous != current || previous.revision.checked_add(1) != Some(next.revision) {
                return Err(invalid());
            }
            tx.set(HEAD, &encode(next)).map_err(io::Error::other)?;
        }
        Request::Consume(expected, key) => {
            if expected != current {
                return Err(invalid());
            }
            let used = number(&tx, &key[..40])?.unwrap_or(0);
            let seen = tx.get(&key).map_err(io::Error::other)?.is_some();
            let next = super::reserve_count(seen, used, limit);
            if next == 0 {
                return Ok((current, false));
            }
            tx.set(&key, &[1]).map_err(io::Error::other)?;
            tx.set(&key[..40], &next.to_be_bytes())
                .map_err(io::Error::other)?;
        }
    }
    tx.set_durability(Durability::Immediate);
    tx.commit().await.map_err(io::Error::other)?;
    Ok((current, true))
}

impl Witness {
    fn provision(dir: &Path, head: PolicyHead, limit: u64) -> io::Result<()> {
        if limit == 0 {
            return Err(invalid());
        }
        let db = Self::start(dir, Some((head, limit)))?;
        drop(db);
        File::open(dir)?.sync_all()
    }

    fn open(dir: &Path) -> io::Result<Self> {
        Self::start(dir, None)
    }

    // One worker serializes the entire read/check/write transaction. Its own
    // runtime also permits synchronous callers already running inside Tokio.
    fn start(dir: &Path, initial: Option<(PolicyHead, u64)>) -> io::Result<Self> {
        let lock = DirectoryLock::acquire(dir)?;
        let path = dir.join("authority.skv");
        if initial.is_some() {
            std::fs::create_dir(&path)?;
        } else if !path.is_dir() {
            return Err(invalid());
        }
        let (send, mut recv) = tokio::sync::mpsc::channel::<(Request, mpsc::SyncSender<Reply>)>(1);
        let (started, ready) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("connect-witness".into())
            .spawn(move || {
                let run = || -> io::Result<()> {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    rt.block_on(async {
                        let db = TreeBuilder::new()
                            .with_path(path)
                            .build()
                            .map_err(io::Error::other)?;
                        if let Some((h, n)) = initial {
                            let mut tx = db.begin().map_err(io::Error::other)?;
                            tx.set(HEAD, &encode(h)).map_err(io::Error::other)?;
                            tx.set(LIMIT, &n.to_be_bytes()).map_err(io::Error::other)?;
                            tx.set_durability(Durability::Immediate);
                            tx.commit().await.map_err(io::Error::other)?;
                        }
                        apply(db.begin().map_err(io::Error::other)?, Request::Current).await?;
                        let _ = started.send(Ok(()));
                        while let Some((request, reply)) = recv.recv().await {
                            let result =
                                apply(db.begin().map_err(io::Error::other)?, request).await;
                            let _ = reply.send(result);
                        }
                        db.close().await.map_err(io::Error::other)
                    })
                };
                if let Err(err) = run() {
                    let _ = started.send(Err(err));
                }
            })?;
        let witness = Self {
            sender: Some(send),
            worker: Some(worker),
            _lock: lock,
        };
        ready.recv().map_err(io::Error::other)??;
        Ok(witness)
    }

    fn call(&self, request: Request) -> Reply {
        let (reply, rx) = mpsc::sync_channel(1);
        self.sender
            .as_ref()
            .ok_or_else(invalid)?
            .try_send((request, reply))
            .map_err(|_| invalid())?;
        rx.recv().map_err(io::Error::other)?
    }
}

impl Authority for Witness {
    fn current(&self) -> io::Result<PolicyHead> {
        Ok(self.call(Request::Current)?.0)
    }
    fn advance(&self, previous: PolicyHead, next: PolicyHead) -> io::Result<()> {
        self.call(Request::Advance(previous, next))?;
        Ok(())
    }
    fn consume(
        &self,
        head: PolicyHead,
        identity: &Identity,
        session: [u8; 32],
    ) -> io::Result<bool> {
        let mut key = [0; 72];
        key[..16].copy_from_slice(&identity.server);
        key[16..32].copy_from_slice(&identity.installation.0);
        key[32..40].copy_from_slice(&identity.generation.to_be_bytes());
        key[40..].copy_from_slice(&session);
        Ok(self.call(Request::Consume(head, key))?.1)
    }
}

const SERVER: [u8; 16] = [3; 16];
const PHONE: Installation = Installation([4; 16]);
const LAPTOP: Installation = Installation([5; 16]);
fn policy() -> Policy {
    let mut p = Policy::new(SERVER, 1);
    for (id, key) in [(PHONE, 1), (LAPTOP, 2)] {
        p.insert(
            Credential::new(SERVER, 1, id, "selah".into(), [key; 32]).unwrap(),
            "alice".into(),
        )
        .unwrap();
    }
    p
}
fn restore(dir: &Path, p: Policy) -> io::Result<Registry> {
    Registry::restore(
        SERVER,
        32.try_into().unwrap(),
        p,
        Box::new(Witness::open(dir)?),
    )
}
fn spend(r: &Registry, id: Installation, n: u8) -> bool {
    r.consume_authenticated(SERVER, id, 1, "selah", [n; 32])
        .unwrap()
}

#[tokio::test]
async fn authenticated_openings_share_policy_and_survive_restart() {
    let dir = Scratch::new();
    let path = &dir.0;
    assert!(Witness::open(path).is_err());
    Witness::provision(path, policy().head(), 2).unwrap();
    assert!(Witness::provision(path, policy().head(), 2).is_err());
    let key = Zeroizing::new([1; 32]);
    let mut flight = [0; 1251];
    flight[..3].copy_from_slice(&[1, 4, 224]);
    let pair = second::packets(&key, [0; 32], &flight);
    let attempt = |r: &Registry, p: &[Vec<u8>; 2]| {
        second::admit(&key, p, |id| {
            r.consume_authenticated(SERVER, PHONE, 1, "selah", id)
                .unwrap()
        })
        .is_ok()
    };
    let r = restore(path, policy()).unwrap();
    assert!(Witness::open(path).is_err());
    let mut bad = pair.clone();
    bad[1][100] ^= 1;
    assert!(!attempt(&r, &bad));
    assert!(attempt(&r, &pair));
    drop(r);
    let r = restore(path, policy()).unwrap();
    assert!(!attempt(&r, &pair));
    assert!(
        !r.consume_authenticated(SERVER, PHONE, 2, "selah", [1; 32])
            .unwrap()
    );
    assert!(spend(&r, PHONE, 1));
    assert!(!spend(&r, PHONE, 2));
    assert!(spend(&r, LAPTOP, 0));
    r.revoke(PHONE).await.unwrap();
    assert!(!spend(&r, PHONE, 3));
    drop(r);
    assert!(restore(path, policy()).is_err());
    use sha2::{Digest, Sha256};
    let mut current = Policy::new(SERVER, 2);
    current
        .retire(PHONE, Sha256::digest([1; 32]).into())
        .unwrap();
    current
        .insert(
            Credential::new(SERVER, 1, LAPTOP, "selah".into(), [2; 32]).unwrap(),
            "alice".into(),
        )
        .unwrap();
    let r = restore(path, current).unwrap();
    assert!(!spend(&r, LAPTOP, 0));
    assert!(spend(&r, LAPTOP, 1));
}

// Each isolated peer trial has fresh provisioning. Production recovery must
// open an existing, independently hosted witness and never auto-provision.
pub(in crate::handshake) struct Owner {
    registry: Registry,
    active: bool,
    _directory: Scratch,
}
impl Owner {
    pub(in crate::handshake) fn new(secret: &[u8; 32]) -> io::Result<Self> {
        let dir = Scratch::new();
        let mut policy = Policy::new(SERVER, 1);
        policy.insert(
            Credential::new(SERVER, 1, PHONE, "selah".into(), *secret)?,
            "alice".into(),
        )?;
        Witness::provision(&dir.0, policy.head(), 8)?;
        Ok(Self {
            registry: restore(&dir.0, policy)?,
            active: true,
            _directory: dir,
        })
    }
    pub(in crate::handshake) fn current(&self) -> bool {
        self.active
    }
    pub(in crate::handshake) fn commit(&mut self, id: [u8; 32]) -> bool {
        if !self.active {
            return false;
        }
        match self
            .registry
            .consume_authenticated(SERVER, PHONE, 1, "selah", id)
        {
            Ok(admitted) => admitted,
            Err(_) => {
                self.active = false;
                false
            }
        }
    }
    pub(in crate::handshake) fn revoke(&mut self) -> io::Result<()> {
        self.active = false;
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(self.registry.revoke(PHONE))
    }
}

#[test]
fn concurrent_attempts_have_one_winner() {
    let dir = Scratch::new();
    Witness::provision(&dir.0, policy().head(), 8).unwrap();
    let r = restore(&dir.0, policy()).unwrap();
    std::thread::scope(|s| {
        let first = s.spawn(|| spend(&r, PHONE, 4));
        let second = s.spawn(|| spend(&r, PHONE, 4));
        assert_ne!(first.join().unwrap(), second.join().unwrap());
    });
}

#[test]
fn lost_acknowledgement_cannot_reopen_consumed_id() {
    struct Lost(Witness);
    impl Authority for Lost {
        fn current(&self) -> io::Result<PolicyHead> {
            self.0.current()
        }
        fn advance(&self, a: PolicyHead, b: PolicyHead) -> io::Result<()> {
            self.0.advance(a, b)
        }
        fn consume(&self, h: PolicyHead, g: &Identity, id: [u8; 32]) -> io::Result<bool> {
            assert!(self.0.consume(h, g, id)?);
            Err(io::ErrorKind::TimedOut.into())
        }
    }
    let dir = Scratch::new();
    Witness::provision(&dir.0, policy().head(), 8).unwrap();
    let r = Registry::restore(
        SERVER,
        1.try_into().unwrap(),
        policy(),
        Box::new(Lost(Witness::open(&dir.0).unwrap())),
    )
    .unwrap();
    assert_eq!(
        r.consume_authenticated(SERVER, PHONE, 1, "selah", [1; 32])
            .unwrap_err()
            .kind(),
        io::ErrorKind::TimedOut
    );
    assert_eq!(
        r.consume_authenticated(SERVER, PHONE, 1, "selah", [2; 32])
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    drop(r);
    let r = restore(&dir.0, policy()).unwrap();
    assert!(!spend(&r, PHONE, 1));
    assert!(spend(&r, PHONE, 2));
}

#[test]
fn abrupt_exit_after_commit_preserves_replay_history() {
    const CHILD: &str = "RUIX_CONNECT_AUTHORITY_TEST_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let r = restore(Path::new(&dir), policy()).unwrap();
        assert!(spend(&r, PHONE, 7));
        std::process::exit(73);
    }
    let dir = Scratch::new();
    Witness::provision(&dir.0, policy().head(), 8).unwrap();
    let outcome = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env(CHILD, &dir.0)
        .output()
        .unwrap();
    assert_eq!(outcome.status.code(), Some(73));
    let r = restore(&dir.0, policy()).unwrap();
    assert!(!spend(&r, PHONE, 7));
    assert!(spend(&r, PHONE, 8));
}

#[tokio::test]
async fn rotation_starts_a_new_namespace_and_fences_stale_policy() {
    let dir = Scratch::new();
    let original = policy().head();
    Witness::provision(&dir.0, original, 1).unwrap();
    let r = restore(&dir.0, policy()).unwrap();
    let new = Installation([6; 16]);
    assert!(spend(&r, PHONE, 9));
    assert!(spend(&r, LAPTOP, 9));
    r.rotate(
        PHONE,
        Credential::new(SERVER, 2, new, "selah".into(), [6; 32]).unwrap(),
    )
    .await
    .unwrap();
    assert!(!spend(&r, PHONE, 10));
    assert!(!spend(&r, LAPTOP, 10));
    assert!(
        r.consume_authenticated(SERVER, new, 2, "selah", [9; 32])
            .unwrap()
    );
    drop(r);
    let db = Witness::open(&dir.0).unwrap();
    let current = db.current().unwrap();
    assert!(db.advance(original, current).is_err());
    assert!(db.current().unwrap() == current);
}

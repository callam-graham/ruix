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

mod backend;
mod dispatch;
const HEAD: &[u8] = b"policy/v1";
const EPOCH: &[u8] = b"owner/v1";
const LIMIT: &[u8] = b"limit/v1";
// Counts and spent keys are fixed-width (40 and 72 bytes respectively).
enum Request {
    Current,
    Claim,
    Begin(PolicyHead, [u8; 72]),
    External(PolicyHead, [u8; 72], [u8; 16]),
    Settled(backend::Receipt),
    Transfer(backend::Fence),
    End([u8; 72]),
    Reaped([u8; 72]),
    Recover(dispatch::Custody),
    Advance(PolicyHead, PolicyHead),
    Consume(PolicyHead, [u8; 72]),
}
type Reply = io::Result<(PolicyHead, bool)>;
struct Witness {
    epoch: u64,
    sender: Option<tokio::sync::mpsc::Sender<(u64, Request, mpsc::SyncSender<Reply>)>>,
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

async fn apply(mut tx: Transaction, epoch: u64, request: Request) -> Reply {
    let current = head(&tx)?;
    let limit = number(&tx, LIMIT)?.filter(|n| *n > 0).ok_or_else(invalid)?;
    let stored = number(&tx, EPOCH)?.ok_or_else(invalid)?;
    if epoch != stored {
        return Err(invalid());
    }
    if matches!(request, Request::Claim) && stored == u64::MAX {
        return Err(invalid());
    }
    let waiting = dispatch::transition(&mut tx, epoch, current, &request)?;
    match request {
        _ if waiting => {}
        Request::Begin(..)
        | Request::External(..)
        | Request::Settled(_)
        | Request::End(..)
        | Request::Reaped(..) => {}
        Request::Claim | Request::Recover(_) | Request::Transfer(_) => {
            let next = super::claim_epoch(stored, epoch);
            if next == 0 {
                return Err(invalid());
            }
            tx.set(EPOCH, &next.to_be_bytes())
                .map_err(io::Error::other)?;
        }
        Request::Current => return Ok((current, true)),
        Request::Advance(_, next) => {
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
            tx.set(&key, &dispatch::reservation(epoch, current))
                .map_err(io::Error::other)?;
            tx.set(&key[..40], &next.to_be_bytes())
                .map_err(io::Error::other)?;
        }
    }
    tx.set_durability(Durability::Immediate);
    tx.commit().await.map_err(io::Error::other)?;
    if waiting {
        return Err(io::ErrorKind::WouldBlock.into());
    }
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
        let (send, mut recv) =
            tokio::sync::mpsc::channel::<(u64, Request, mpsc::SyncSender<Reply>)>(dispatch::CAP);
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
                            tx.set(dispatch::SLOT, &dispatch::EMPTY)
                                .map_err(io::Error::other)?;
                            tx.set(HEAD, &encode(h)).map_err(io::Error::other)?;
                            tx.set(EPOCH, &0u64.to_be_bytes())
                                .map_err(io::Error::other)?;
                            tx.set(LIMIT, &n.to_be_bytes()).map_err(io::Error::other)?;
                            tx.set_durability(Durability::Immediate);
                            tx.commit().await.map_err(io::Error::other)?;
                        }
                        let tx = db.begin().map_err(io::Error::other)?;
                        let epoch = number(&tx, EPOCH)?.ok_or_else(invalid)?;
                        apply(tx, epoch, Request::Current).await?;
                        let _ = started.send(Ok(()));
                        while let Some((owner, request, reply)) = recv.recv().await {
                            let result =
                                apply(db.begin().map_err(io::Error::other)?, owner, request).await;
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
            epoch: 0,
            sender: Some(send),
            worker: Some(worker),
            _lock: lock,
        };
        ready.recv().map_err(io::Error::other)??;
        Ok(witness)
    }

    // Only the local administrator can transfer the writer. A reopened
    // handle has no automatic right to resume a previously claimed epoch.
    fn claim(&mut self, previous: u64) -> io::Result<()> {
        let next = previous.checked_add(1).ok_or_else(invalid)?;
        self.call_at(previous, Request::Claim)?;
        self.epoch = next;
        Ok(())
    }

    fn call(&self, request: Request) -> Reply {
        self.call_at(self.epoch, request)
    }

    fn call_at(&self, owner: u64, request: Request) -> Reply {
        let (reply, rx) = mpsc::sync_channel(1);
        self.sender
            .as_ref()
            .ok_or_else(invalid)?
            .try_send((owner, request, reply))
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
        Ok(self
            .call(Request::Consume(head, scope(identity, session)))?
            .1)
    }
}

fn scope(identity: &Identity, session: [u8; 32]) -> [u8; 72] {
    let mut key = [0; 72];
    key[..16].copy_from_slice(&identity.server);
    key[16..32].copy_from_slice(&identity.installation.0);
    key[32..40].copy_from_slice(&identity.generation.to_be_bytes());
    key[40..].copy_from_slice(&session);
    key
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
    let current = revoked();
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

fn revoked() -> Policy {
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
    current
}

mod two_host;

// The VM runner kills QEMU at the marker while the witness is still open.
#[test]
#[ignore = "requires disposable ext4 guest"]
fn power_cut() {
    fn cut() -> ! {
        println!("CUT-READY");
        loop {
            thread::park();
        }
    }
    let path = Path::new("/data");
    let action = std::env::var("CONNECT_BOOT").unwrap();
    match action.as_str() {
        "load" => {
            let head = policy().head();
            Witness::provision(path, head, 256).unwrap();
            let db = Witness::open(path).unwrap();
            for n in 0..=255u8 {
                assert!(db.call(Request::Consume(head, load_key(n))).unwrap().1);
                println!("ACK {n}");
            }
            panic!("missed interruption window");
        }
        "inspect" => {
            let recovered = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(inspect_prefix(path));
            let db = Witness::open(path).unwrap();
            let head = policy().head();
            assert!(db.current().unwrap() == head);
            for n in 0..recovered {
                assert!(!db.call(Request::Consume(head, load_key(n))).unwrap().1);
            }
            assert!(
                db.call(Request::Consume(head, load_key(recovered)))
                    .unwrap()
                    .1
            );
            println!("RECOVERED {recovered}");
            println!("PREFIX-PASSED");
        }
        _ => checkpoint(path, &action, || cut()),
    }
}

// One grant, ordered IDs. Inspect the raw rows before attempting any replay.
fn load_key(n: u8) -> [u8; 72] {
    let mut key = [42; 72];
    key[40..].fill(n);
    key
}

async fn inspect_prefix(path: &Path) -> u8 {
    let _lock = DirectoryLock::acquire(path).unwrap();
    let db = TreeBuilder::new()
        .with_path(path.join("authority.skv"))
        .build()
        .unwrap();
    let tx = db.begin().unwrap();
    let count = u8::try_from(number(&tx, &load_key(0)[..40]).unwrap().unwrap()).unwrap();
    let expected = dispatch::reservation(0, policy().head());
    for n in 0..=255u8 {
        let row = tx.get(&load_key(n)).unwrap();
        assert_eq!(row.as_deref(), (n < count).then_some(expected.as_slice()));
    }
    drop(tx);
    db.close().await.unwrap();
    count
}

// Physical lab only. The controller chooses a fresh, persistent directory.
// This hook never requests a reboot or changes the machine's power state.
#[test]
#[ignore = "manual checkpoint on a disposable physical lab machine"]
fn physical_checkpoint() {
    let dir = std::env::temp_dir();
    let step = std::env::var("CONNECT_BOOT").unwrap();
    let steps = ["write", "advance", "reserve", "hold", "check"];
    let rehearsal = std::env::var("CONNECT_MODE").unwrap() == "rehearse";
    let i = steps.iter().position(|&s| s == step).unwrap();
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    assert_eq!(boot.trim().len(), 36);
    if i > 0 {
        let last = std::fs::read_to_string(dir.join(steps[i - 1])).unwrap();
        assert_eq!(last == boot, rehearsal);
    }
    // Persist the attempt before opening the database. A missing marker or
    // ambiguous outcome invalidates the run and requires a fresh directory.
    let mut record = File::create_new(dir.join(&step)).unwrap();
    std::io::Write::write_all(&mut record, boot.as_bytes()).unwrap();
    record.sync_all().unwrap();
    File::open(&dir).unwrap().sync_all().unwrap();
    checkpoint(&dir, &step, || {
        if !rehearsal {
            println!("MANUAL-READY {step} {}", boot.trim());
            loop {
                thread::park();
            }
        }
    });
}

#[test]
fn clean_rehearsal() {
    let dir = Scratch::new();
    for step in ["write", "advance", "reserve", "hold", "check"] {
        checkpoint(&dir.0, step, || {});
    }
}

fn checkpoint(path: &Path, step: &str, cut: impl FnOnce()) {
    match step {
        "write" => {
            Witness::provision(path, policy().head(), 8).unwrap();
            let r = restore(path, policy()).unwrap();
            for n in 0..6 {
                assert!(spend(&r, LAPTOP, n));
            }
            drop(r);
            let mut db = Witness::open(path).unwrap();
            db.claim(0).unwrap();
            cut()
        }
        "advance" => {
            let mut db = Witness::open(path).unwrap();
            assert!(db.claim(0).is_err());
            db.claim(1).unwrap();
            db.advance(policy().head(), revoked().head()).unwrap();
            cut()
        }
        "reserve" => {
            let mut db = Witness::open(path).unwrap();
            db.claim(2).unwrap();
            assert!(db.current().unwrap() == revoked().head());
            let r =
                Registry::restore(SERVER, 32.try_into().unwrap(), revoked(), Box::new(db)).unwrap();
            // The process and all storage handles remain live until host kill.
            assert!(spend(&r, LAPTOP, 6));
            cut()
        }
        "hold" => {
            let mut db = Witness::open(path).unwrap();
            db.claim(3).unwrap();
            let h = revoked().head();
            assert!(db.call(Request::Consume(h, [99; 72])).unwrap().1);
            db.call(Request::Begin(h, [99; 72])).unwrap();
            assert_eq!(db.claim(4).unwrap_err().kind(), io::ErrorKind::WouldBlock);
            cut()
        }
        "check" => {
            let mut db = Witness::open(path).unwrap();
            assert!(db.current().is_err());
            assert!(db.claim(0).is_err());
            // Only the disposable guest controller knows the previous guest stopped.
            assert!(
                db.call_at(4, Request::Consume(revoked().head(), [98; 72]))
                    .is_err()
            );
            db.call_at(4, Request::Reaped([99; 72])).unwrap();
            db.claim(4).unwrap();
            assert!(
                !db.call(Request::Consume(revoked().head(), [99; 72]))
                    .unwrap()
                    .1
            );
            assert!(db.current().unwrap() == revoked().head());
            let r =
                Registry::restore(SERVER, 32.try_into().unwrap(), revoked(), Box::new(db)).unwrap();
            for n in 0..7 {
                assert!(!spend(&r, LAPTOP, n));
            }
            assert!(spend(&r, LAPTOP, 7));
            assert!(!spend(&r, LAPTOP, 8));
            println!("RECOVERY-PASSED");
        }
        _ => panic!(),
    }
}

#[test]
fn competing_claims_fence_every_old_operation() {
    let dir = Scratch::new();
    let h = policy().head();
    Witness::provision(&dir.0, h, 8).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    thread::scope(|s| {
        let claim = || db.call_at(0, Request::Claim).is_ok();
        let a = s.spawn(claim);
        let b = s.spawn(claim);
        assert_ne!(a.join().unwrap(), b.join().unwrap());
    });
    assert!(db.current().is_err());
    assert!(db.advance(h, revoked().head()).is_err());
    assert!(db.call(Request::Consume(h, [0; 72])).is_err());
    drop(db);
    let mut db = Witness::open(&dir.0).unwrap();
    assert!(db.claim(0).is_err());
    db.claim(1).unwrap();
    assert!(db.current().unwrap() == h);
    assert!(db.call(Request::Consume(h, [0; 72])).unwrap().1);
}

#[test]
fn interrupted_drain_only_accepts_matching_finish_and_retirement() {
    let dir = Scratch::new();
    let h = policy().head();
    let next = revoked().head();
    Witness::provision(&dir.0, h, 8).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    let key = [7; 72];
    let other = [8; 72];
    assert!(db.call(Request::Begin(h, key)).is_err());
    for id in [key, other] {
        assert!(db.call(Request::Consume(h, id)).unwrap().1);
    }
    db.call(Request::Begin(h, key)).unwrap();
    assert!(db.call(Request::Begin(h, key)).is_err());
    assert_eq!(
        db.advance(h, next).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(db);
    let mut db = Witness::open(&dir.0).unwrap();
    assert!(db.current().unwrap() == h);
    assert!(db.call(Request::End(other)).is_err());
    assert!(db.call(Request::Consume(h, [9; 72])).is_err());
    assert!(db.call(Request::Begin(h, other)).is_err());
    assert!(db.advance(h, next).is_err());
    assert!(db.claim(0).is_err());
    db.call(Request::End(key)).unwrap();
    assert!(db.call(Request::End(key)).is_err());
    drop(db);
    let mut db = Witness::open(&dir.0).unwrap();
    assert!(db.claim(0).is_err());
    assert!(db.advance(h, Policy::new(SERVER, 2).head()).is_err());
    assert!(db.call(Request::Begin(h, other)).is_err());
    db.advance(h, next).unwrap();
    assert!(db.call(Request::Begin(h, other)).is_err());
    assert!(db.call(Request::Begin(next, other)).is_err());
    assert!(!db.call(Request::Consume(next, key)).unwrap().1);
}

#[test]
fn async_retirement_waits_for_backend_completion() {
    let dir = Scratch::new();
    let h = policy().head();
    let next = revoked().head();
    Witness::provision(&dir.0, h, 8).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    let key = [11; 72];
    assert!(db.call(Request::Consume(h, key)).unwrap().1);
    let (started, active) = mpsc::sync_channel(0);
    let (finish, done) = mpsc::sync_channel(0);
    thread::scope(|scope| {
        let worker = &db;
        let job = scope.spawn(move || {
            worker.call(Request::Begin(h, key)).unwrap();
            started.send(()).unwrap();
            done.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            worker.call(Request::End(key)).unwrap();
        });
        active.recv().unwrap();
        assert_eq!(
            db.advance(h, next).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(db.current().unwrap() == h);
        finish.send(()).unwrap();
        job.join().unwrap();
        db.advance(h, next).unwrap();
        assert!(db.current().unwrap() == next);
        assert!(db.call(Request::Begin(h, key)).is_err());
    });
}

#[test]
fn independent_grants_overlap_and_drain_across_restart() {
    let dir = Scratch::new();
    let h = policy().head();
    let next = revoked().head();
    Witness::provision(&dir.0, h, 8).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    let key = |installation, n| {
        scope(
            &Identity {
                server: SERVER,
                installation,
                generation: 1,
                service: "selah".into(),
                user: "alice".into(),
            },
            [n; 32],
        )
    };
    let a = key(PHONE, 1);
    let b = key(LAPTOP, 1);
    let duplicate = key(PHONE, 2);
    for k in [a, b, duplicate] {
        assert!(db.call(Request::Consume(h, k)).unwrap().1);
    }
    thread::scope(|s| {
        let worker = &db;
        let jobs = [a, b].map(|k| s.spawn(move || worker.call(Request::Begin(h, k))));
        for job in jobs {
            job.join().unwrap().unwrap();
        }
    });
    assert!(db.call(Request::Begin(h, duplicate)).is_err());
    assert_eq!(
        db.advance(h, next).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(db);
    let db = Witness::open(&dir.0).unwrap();
    assert!(db.call_at(1, Request::Reaped(a)).is_err());
    assert!(db.call(Request::Reaped(duplicate)).is_err());
    db.call(Request::Reaped(a)).unwrap();
    assert!(db.call(Request::Reaped(a)).is_err());
    assert!(db.advance(h, next).is_err());
    assert!(db.current().unwrap() == h);
    db.call(Request::End(b)).unwrap();
    db.advance(h, next).unwrap();
    assert!(db.current().unwrap() == next);
    assert!(!db.call(Request::Consume(next, b)).unwrap().1);
}

#[test]
fn recovery_requires_matching_custody_and_preserves_replay() {
    let dir = Scratch::new();
    let h = policy().head();
    Witness::provision(&dir.0, h, 2).unwrap();
    let mut db = Witness::open(&dir.0).unwrap();
    db.claim(0).unwrap();
    let key = [9; 72];
    db.call(Request::Consume(h, key)).unwrap();
    db.call(Request::Begin(h, key)).unwrap();
    let recover = |epoch, ticket, exclusive| {
        Request::Recover(dispatch::Custody {
            epoch,
            ticket,
            exclusive,
        })
    };
    assert!(db.call(recover(1, key, true)).is_err());
    assert_eq!(db.claim(1).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    for req in [
        recover(1, key, false),
        recover(0, key, true),
        recover(1, [8; 72], true),
    ] {
        assert!(db.call(req).is_err());
        assert!(db.current().unwrap() == h);
    }
    db.call(recover(1, key, true)).unwrap();
    drop(db);
    let db = Witness::open(&dir.0).unwrap();
    assert!(db.call_at(1, recover(1, key, true)).is_err());
    assert!(db.call_at(2, recover(1, key, true)).is_err());
    assert!(!db.call_at(2, Request::Consume(h, key)).unwrap().1);
}

#[tokio::test]
async fn reopen_rejects_inconsistent_active_reservation() {
    let dir = Scratch::new();
    let h = policy().head();
    Witness::provision(&dir.0, h, 2).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    let key = [7; 72];
    db.call(Request::Consume(h, key)).unwrap();
    db.call(Request::Begin(h, key)).unwrap();
    drop(db);
    let tree = TreeBuilder::new()
        .with_path(dir.0.join("authority.skv"))
        .build()
        .unwrap();
    let mut tx = tree.begin().unwrap();
    tx.set(&key, &dispatch::reservation(0, h)).unwrap();
    tx.set_durability(Durability::Immediate);
    tx.commit().await.unwrap();
    tree.close().await.unwrap();
    drop(tree);
    assert!(Witness::open(&dir.0).is_err());
}

#[test]
fn full_dispatch_drains_in_arbitrary_order() {
    let dir = Scratch::new();
    let h = policy().head();
    Witness::provision(&dir.0, h, 16).unwrap();
    let db = Witness::open(&dir.0).unwrap();
    thread::scope(|s| {
        let worker = &db;
        for n in 1..=8 {
            s.spawn(move || {
                assert!(worker.call(Request::Consume(h, [n; 72])).unwrap().1);
                worker.call(Request::Begin(h, [n; 72])).unwrap();
            });
        }
    });
    assert!(db.call(Request::Consume(h, [9; 72])).unwrap().1);
    assert!(db.call(Request::Begin(h, [9; 72])).is_err());
    assert_eq!(
        db.advance(h, revoked().head()).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(db);
    let db = Witness::open(&dir.0).unwrap();
    for n in [4, 2, 7, 6, 5, 1, 8, 3] {
        assert!(db.advance(h, revoked().head()).is_err());
        assert!(db.call(Request::Begin(h, [9; 72])).is_err());
        db.call(Request::End([n; 72])).unwrap();
    }
    db.advance(h, revoked().head()).unwrap();
}

// Disposable external application. Only the trusted controller starts
// commands. A fresh process opens the independent queue for every action.
use super::*;
use std::{env, fs, process::Command};

const ID: &[u8] = b"application";
const COUNTER: &[u8] = b"counter";
const CHILD: &str = "handshake::freshness::authority::backend::application";

pub(super) struct Fence {
    pub(super) id: [u8; 16],
    pub(super) epoch: u64,
}

pub(super) struct Receipt {
    pub(super) id: [u8; 16],
    pub(super) epoch: u64,
    pub(super) key: [u8; 72],
}

pub(super) struct App {
    path: std::path::PathBuf,
    pub(super) id: [u8; 16],
}

impl App {
    pub(super) fn provision(path: &Path, epoch: u64) -> Self {
        fs::create_dir(path).unwrap();
        let mut id = [0; 16];
        getrandom::fill(&mut id).unwrap();
        let app = Self {
            path: path.into(),
            id,
        };
        assert_eq!(app.run("init", epoch, [0; 72]), 0);
        File::open(path.parent().unwrap())
            .unwrap()
            .sync_all()
            .unwrap();
        app
    }

    pub(super) fn run(&self, op: &str, epoch: u64, key: [u8; 72]) -> u64 {
        let output = Command::new(env::current_exe().unwrap())
            .args(["--ignored", "--exact", CHILD, "--nocapture"])
            .env("CONNECT_APPLICATION", &self.path)
            .env("CONNECT_OPERATION", op)
            .env("CONNECT_EPOCH", epoch.to_string())
            .env(
                "CONNECT_INPUT",
                self.id
                    .iter()
                    .chain(key.iter())
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .find_map(|s| s.strip_prefix("RESULT "))
            .unwrap()
            .parse()
            .unwrap()
    }

    pub(super) fn receipt(&self, epoch: u64, key: [u8; 72]) -> Option<Receipt> {
        (self.run("receipt", epoch, key) == 1).then_some(Receipt {
            id: self.id,
            epoch,
            key,
        })
    }

    pub(super) fn fence(&self, owner: u64) -> Fence {
        let epoch = self.run("fence", owner, [0; 72]);
        assert_eq!(owner.checked_add(1), Some(epoch));
        Fence { id: self.id, epoch }
    }
}

#[tokio::test]
#[ignore = "controlled application subprocess"]
async fn application() {
    let path = std::path::PathBuf::from(env::var_os("CONNECT_APPLICATION").unwrap());
    let _lock = DirectoryLock::acquire(&path).unwrap();
    let op = env::var("CONNECT_OPERATION").unwrap();
    let epoch = env::var("CONNECT_EPOCH").unwrap().parse::<u64>().unwrap();
    let input = env::var("CONNECT_INPUT")
        .unwrap()
        .split(',')
        .map(|s| s.parse::<u8>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(input.len(), 88);
    let (id, key) = input.split_at(16);
    let store = path.join("app.skv");
    if op == "init" {
        fs::create_dir(&store).unwrap();
    } else {
        assert!(store.is_dir());
    }
    let db = TreeBuilder::new().with_path(store).build().unwrap();
    let mut tx = db.begin().unwrap();
    let mut result = 0;
    if op == "init" {
        tx.set(ID, id).unwrap();
        tx.set(EPOCH, &epoch.to_be_bytes()).unwrap();
        tx.set(COUNTER, &0u64.to_be_bytes()).unwrap();
    } else {
        assert_eq!(tx.get(ID).unwrap().unwrap().as_slice(), id);
        let current = number(&tx, EPOCH).unwrap().unwrap();
        let count = number(&tx, COUNTER).unwrap().unwrap();
        let row = tx.get(key).unwrap();
        match op.as_str() {
            "receipt" => {
                let mut expected = epoch.to_be_bytes().to_vec();
                expected.push(1);
                result = u64::from(row.as_deref() == Some(expected.as_slice()));
            }
            "inspect" => result = count,
            "queue" if current == epoch && row.is_none() => {
                let mut value = epoch.to_be_bytes().to_vec();
                value.push(0);
                tx.set(key, &value).unwrap();
                result = 1;
            }
            "commit" => {
                if let Some(row) = row {
                    assert_eq!(row.len(), 9);
                    let queued = u64::from_be_bytes(row[..8].try_into().unwrap());
                    if super::super::effect(current, epoch, queued, row[8] != 0) {
                        let mut receipt = queued.to_be_bytes().to_vec();
                        receipt.push(1);
                        tx.set(key, &receipt).unwrap();
                        tx.set(COUNTER, &count.checked_add(1).unwrap().to_be_bytes())
                            .unwrap();
                        result = 1;
                    }
                }
            }
            "fence" => {
                let next = epoch.checked_add(1).unwrap();
                assert!(current == epoch || current == next);
                tx.set(EPOCH, &next.to_be_bytes()).unwrap();
                result = next;
            }
            "queue" => {}
            _ => panic!("unknown action"),
        }
    }
    tx.set_durability(Durability::Immediate);
    tx.commit().await.unwrap();
    db.close().await.unwrap();
    if op == "init" {
        File::open(path).unwrap().sync_all().unwrap();
    }
    println!("\nRESULT {result}");
}

#[test]
fn lost_receipt_and_mixed_custody() {
    let dir = Scratch::new();
    let h = policy().head();
    Witness::provision(&dir.0, h, 16).unwrap();
    let mut db = Witness::open(&dir.0).unwrap();
    db.claim(0).unwrap();
    let app = App::provision(&dir.0.join("app"), 1);
    let other = App::provision(&dir.0.join("other"), 1);
    let k = [9; 72];
    assert!(db.call(Request::Consume(h, k)).unwrap().1);
    db.call(Request::External(h, k, app.id)).unwrap();
    assert!(db.call(Request::End(k)).is_err());
    assert!(db.call(Request::Reaped(k)).is_err());
    for a in [&app, &other] {
        assert_eq!(a.run("queue", 1, k), 1);
        assert_eq!(a.run("queue", 1, k), 0);
        assert!(a.receipt(1, k).is_none());
        assert_eq!(a.run("commit", 1, k), 1);
        assert_eq!(a.run("commit", 1, k), 0);
        assert_eq!(a.run("inspect", 1, k), 1);
    }
    assert!(
        db.call(Request::Settled(other.receipt(1, k).unwrap()))
            .is_err()
    );
    db.call(Request::Settled(app.receipt(1, k).unwrap()))
        .unwrap();
    assert!(
        db.call(Request::Settled(app.receipt(1, k).unwrap()))
            .is_err()
    );
    let local = [10; 72];
    let queued = [11; 72];
    for key in [local, queued] {
        assert!(db.call(Request::Consume(h, key)).unwrap().1);
    }
    db.call(Request::Begin(h, local)).unwrap();
    db.call(Request::External(h, queued, app.id)).unwrap();
    assert_eq!(app.run("queue", 1, queued), 1);
    assert_eq!(db.claim(1).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert!(db.call(Request::Transfer(app.fence(1))).is_err());
    db.call(Request::End(local)).unwrap();
    assert!(db.call(Request::Transfer(other.fence(1))).is_err());
    db.call(Request::Transfer(app.fence(1))).unwrap();
    assert!(db.call(Request::Transfer(app.fence(1))).is_err());
    for epoch in [1, 2] {
        assert_eq!(app.run("commit", epoch, queued), 0);
    }
    assert_eq!(app.run("inspect", 2, queued), 1);
}

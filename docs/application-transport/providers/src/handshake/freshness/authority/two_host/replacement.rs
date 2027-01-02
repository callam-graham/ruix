// A replacement can take custody only on the original trusted host and
// directory. All effects in this fixture run inside the lock-holding worker.
use super::*;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

fn marker(epoch: u64) -> PathBuf {
    env::temp_dir().join(format!("worker-{epoch}"))
}

fn wait_for(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(12);
    while !ready() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn supervisor(owner: u64) -> ! {
    let dir = env::temp_dir().join("supervisor");
    fs::create_dir(&dir).unwrap();
    let _guard = DirectoryLock::acquire(&dir).unwrap();
    // This process deliberately exits before waiting for its child.
    let mut worker = Command::new(env::current_exe().unwrap())
        .env("CONNECT_WORKER", "1")
        .stdin(Stdio::inherit())
        .args(["--ignored", "--exact", GATEWAY, "--nocapture"])
        .spawn()
        .unwrap();
    wait_for(|| {
        assert!(worker.try_wait().unwrap().is_none());
        marker(owner).exists()
    });
    std::process::exit(75)
}

pub(super) fn orphan(owner: u64, session: [u8; 32]) -> ! {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(marker(owner))
        .unwrap();
    let identity = Identity {
        server: SERVER,
        generation: 1,
        installation: PHONE,
        service: "selah".into(),
        user: "alice".into(),
    };
    file.write_all(&scope(&identity, session)).unwrap();
    file.sync_all().unwrap();
    File::open(env::temp_dir()).unwrap().sync_all().unwrap();
    wait_for(|| DirectoryLock::acquire(&env::temp_dir().join("supervisor")).is_ok());
    // SSH stdin disappears with the supervisor. Keep the worker alive
    // until the test observes a refused replacement on a separate channel.
    println!("\nRX orphan");
    io::stdout().flush().unwrap();
    wait_for(|| marker(owner).with_extension("observed").exists());
    std::process::exit(76)
}

pub(super) fn probe(owner: u64) {
    let _supervisor = DirectoryLock::acquire(&env::temp_dir().join("supervisor")).unwrap();
    let _gateway = match DirectoryLock::acquire(&env::temp_dir()) {
        Ok(lock) => lock,
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
            println!("\nRX busy");
            File::create_new(marker(owner).with_extension("observed")).unwrap();
            return;
        }
        Err(err) => panic!("{err}"),
    };
    let key: [u8; 72] = fs::read(marker(owner)).unwrap().try_into().unwrap();
    assert_eq!(
        ask(&format!("custody {owner} {key:?}")).unwrap(),
        "committed"
    );
}

// The permit remains blocked if the second authenticated connection is
// lost. The replacement keeps the directory locked until the commit reply.
pub(super) fn replace(mut command: Command, db: &Witness, owner: u64, key: [u8; 72], busy: bool) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reported = false;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        let Some(msg) = line.strip_prefix("RX ") else {
            continue;
        };
        assert!(!reported);
        reported = true;
        if busy {
            assert_eq!(msg, "busy");
            continue;
        }
        assert_eq!(msg, format!("rpc {owner} 1 custody {owner} {key:?}"));
        let proof = dispatch::Custody {
            epoch: owner,
            ticket: key,
            exclusive: true,
        };
        db.call_at(owner, Request::Recover(proof)).unwrap();
        writeln!(child.stdin.take().unwrap(), "{owner} 1 committed").unwrap();
    }
    assert!(child.wait().unwrap().success() && reported);
}

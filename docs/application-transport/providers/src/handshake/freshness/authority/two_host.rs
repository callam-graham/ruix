// One synchronous synthetic gateway per SSH process. No policy mutation RPC.
// Both ends know exactly two possible policy snapshots and two installations.
use super::*;
mod flights;
mod pilot;
mod replacement;
mod stream;
use flights::echo;
use std::net::Ipv4Addr;
use std::{
    env,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

fn snapshot(n: &str) -> Policy {
    match n {
        "1" => policy(),
        "2" => revoked(),
        _ => panic!("unknown fixture"),
    }
}

struct Remote;
// Each process gets one ordered control pipe. No retries on a failed pipe.
fn submit(request: &str) -> io::Result<(u64, u64)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ISSUED: AtomicU64 = AtomicU64::new(0);
    let previous = ISSUED
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_add(1))
        .map_err(|_| invalid())?;
    let owner = env::var("CONNECT_OWNER")
        .unwrap()
        .parse::<u64>()
        .map_err(|_| invalid())?;
    println!("\nRX rpc {owner} {} {request}", previous + 1);
    io::stdout().flush()?;
    Ok((owner, previous))
}
fn ask(request: &str) -> io::Result<String> {
    let (owner, previous) = submit(request)?;
    read_reply(io::stdin().lock(), owner, previous)
}
fn pending(request: &str) -> mpsc::Receiver<io::Result<String>> {
    let issued = submit(request);
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = tx.send(
            issued.and_then(|(owner, previous)| read_reply(io::stdin().lock(), owner, previous)),
        );
    });
    rx
}
fn read_reply(input: impl BufRead, owner: u64, previous: u64) -> io::Result<String> {
    let mut line = String::new();
    input.take(1025).read_line(&mut line)?;
    if line.len() > 1024 || !line.ends_with('\n') {
        return Err(invalid());
    }
    let mut fields = line[..line.len() - 1].splitn(3, ' ');
    let mut number = || {
        fields
            .next()
            .ok_or_else(invalid)?
            .parse::<u64>()
            .map_err(|_| invalid())
    };
    if super::super::accept_reply(owner, number()?, previous, number()?) == 0 {
        return Err(invalid());
    }
    fields
        .next()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(invalid)
}

#[test]
fn control_reply_requires_a_complete_matching_frame() {
    assert_eq!(read_reply(&b"3 7 held\n"[..], 3, 6).unwrap(), "held");
    for bad in [
        "3 6 held\n",
        "3 8 held\n",
        "4 7 held\n",
        "3 7 held",
        "3 7 \n",
        "3 0 held\n",
    ] {
        assert!(read_reply(bad.as_bytes(), 3, 6).is_err());
    }
    assert!(read_reply(format!("3 7 {}\n", "x".repeat(1024)).as_bytes(), 3, 6).is_err());
}
impl Authority for Remote {
    fn current(&self) -> io::Result<PolicyHead> {
        Ok(snapshot(&ask("head")?).head())
    }
    fn advance(&self, _: PolicyHead, _: PolicyHead) -> io::Result<()> {
        Err(invalid())
    }
    fn consume(&self, head: PolicyHead, who: &Identity, id: [u8; 32]) -> io::Result<bool> {
        assert!(head == snapshot(&head.revision.to_string()).head());
        assert_eq!(id, [id[0]; 32]);
        assert_eq!(who.server, SERVER);
        assert_eq!(who.generation, 1);
        assert_eq!(who.service, "selah");
        assert_eq!(who.user, "alice");
        let grant = match who.installation {
            PHONE => "phone",
            LAPTOP => "laptop",
            _ => return Err(invalid()),
        };
        match ask(&format!("consume {} {grant} {}", head.revision, id[0]))?.as_str() {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(invalid()),
        }
    }
}

// Only the two public fixture heads are serialized. The real credentials
// stay in the synthetic policy constructors.
fn publish(path: &Path, head: PolicyHead) -> io::Result<()> {
    let temp = path.with_extension("writing");
    let mut file = File::options().write(true).create_new(true).open(&temp)?;
    file.write_all(&encode(head))?;
    file.sync_all()?;
    std::fs::rename(temp, path)?;
    File::open(path.parent().unwrap())?.sync_all()
}

fn load(path: &Path) -> io::Result<Policy> {
    let bytes = std::fs::read(path)?;
    [policy(), revoked()]
        .into_iter()
        .find(|p| encode(p.head()).as_slice() == bytes)
        .ok_or_else(invalid)
}

fn reconcile(path: &Path, expected: PolicyHead) -> io::Result<()> {
    let candidate = load(&path.with_extension("candidate"))?;
    if candidate.head() != expected {
        return Err(invalid());
    }
    publish(path, expected)
}

#[test]
fn candidate_needs_exact_witness_match() {
    let dir = Scratch::new();
    let path = dir.0.join("snapshot");
    let candidate = path.with_extension("candidate");
    publish(&path, policy().head()).unwrap();
    publish(&candidate, revoked().head()).unwrap();
    assert!(reconcile(&path, policy().head()).is_err());
    let mut damaged = encode(revoked().head());
    damaged[39] ^= 1;
    std::fs::write(candidate, damaged).unwrap();
    assert!(reconcile(&path, revoked().head()).is_err());
    assert!(load(&path).unwrap().head() == policy().head());
}

#[test]
#[ignore = "run through two-host.sh"]
fn gateway() {
    let case = env::var("CONNECT_CASE").unwrap();
    let owner = env::var("CONNECT_OWNER").unwrap().parse().unwrap();
    if case == "replace" {
        return replacement::probe(owner);
    }
    if case == "orphan" && env::var_os("CONNECT_WORKER").is_none() {
        replacement::supervisor(owner);
    }
    // The supervisor is the only source of a positive exit receipt. Its
    // worker owns all echo effects, starts no descendants and exits without
    // returning the permit. EOF or a failed SSH session is never a receipt.
    if case == "abandon" && env::var_os("CONNECT_WORKER").is_none() {
        let status = Command::new(env::current_exe().unwrap())
            .env("CONNECT_WORKER", "1")
            .args(["--ignored", "--exact", GATEWAY, "--nocapture"])
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(74));
        let _lock = DirectoryLock::acquire(&env::temp_dir()).unwrap();
        println!("\nRX reaped {}", env::var("CONNECT_OWNER").unwrap());
        return;
    }
    let _lock = DirectoryLock::acquire(&env::temp_dir()).unwrap();
    let path = env::temp_dir().join("snapshot");
    match case.as_str() {
        "fresh" => publish(&path, policy().head()).unwrap(),
        "retire" | "revoke-drain" => {
            publish(&path.with_extension("candidate"), revoked().head()).unwrap()
        }
        "updated" | "recover" => {
            assert!(load(&path).unwrap().head() == policy().head());
            reconcile(&path, Remote.current().unwrap()).unwrap();
        }
        "rollback" => publish(&path, policy().head()).unwrap(),
        _ => {}
    }
    let p = load(&path).unwrap();
    let registry = Registry::restore(SERVER, 32.try_into().unwrap(), p, Box::new(Remote));
    match case.as_str() {
        "fresh" => {
            let r = registry.unwrap();
            assert!(echo(&r, 1));
            assert!(spend(&r, LAPTOP, 1));
        }
        "lost" => {
            let r = registry.unwrap();
            assert!(!echo(&r, 2));
            assert!(
                r.consume_authenticated(SERVER, LAPTOP, 1, "selah", [7; 32])
                    .is_err()
            );
        }
        "restart" => {
            let r = registry.unwrap();
            assert!(!echo(&r, 1));
            assert!(!echo(&r, 2));
            assert!(echo(&r, 3));
        }
        "stream" => assert!(echo(&registry.unwrap(), 14)),
        "gateway-loss" => {
            echo(&registry.unwrap(), 17);
            panic!("lost gateway returned");
        }
        "orphan" => {
            echo(&registry.unwrap(), 15);
            panic!("orphan returned");
        }
        "abandon" => {
            echo(&registry.unwrap(), 13);
            panic!("abandoned worker returned");
        }
        "stale-reply" => assert!(!echo(&registry.unwrap(), 16)),
        "damaged" => assert!(!echo(&registry.unwrap(), 8)),
        "cancel-held" => assert!(!echo(&registry.unwrap(), 11)),
        "revoke-drain" => assert!(echo(&registry.unwrap(), 12)),
        "late" => assert!(!echo(&registry.unwrap(), 9)),
        "drain" => assert!(echo(&registry.unwrap(), 10)),
        "cancel" => assert!(!echo(&registry.unwrap(), 5)),
        "takeover" => assert!(!echo(&registry.unwrap(), 6)),
        "disconnect" => assert!(!echo(&registry.unwrap(), 7)),
        "retire" => {
            assert!(!echo(&registry.unwrap(), 4));
            // Simulate interruption after witness advance, before publication.
            std::process::exit(73);
        }
        "rollback" | "offline" => assert!(registry.is_err()),
        "updated" | "recover" => {
            let r = registry.unwrap();
            assert!(!spend(&r, PHONE, 4));
            assert!(!spend(&r, LAPTOP, 1));
            assert_eq!(spend(&r, LAPTOP, 2), case == "updated");
        }
        _ => panic!(),
    }
    println!("\nRX done");
}

const GATEWAY: &str = "handshake::freshness::authority::two_host::gateway";

fn trial(dir: &Path, case: &str, local: Option<&Path>, previous: u64) -> u64 {
    let mut db = Witness::open(dir).unwrap();
    db.claim(previous).unwrap();
    let owner = db.epoch;
    let app =
        (case == "gateway-loss").then(|| backend::App::provision(&dir.join("external"), owner));
    let (here, there) = if local.is_some() {
        (Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST)
    } else {
        (
            env::var("CONNECT_LOCAL").unwrap().parse().unwrap(),
            env::var("CONNECT_REMOTE").unwrap().parse().unwrap(),
        )
    };
    assert!(there.is_private() || there.is_loopback());
    let socket = flights::bind(here);
    let client = socket.local_addr().unwrap();
    let command = |case: &str| {
        if let Some(path) = local {
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.env("CONNECT_BIND", there.to_string())
                .env("CONNECT_CLIENT", client.to_string())
                .env("CONNECT_OWNER", owner.to_string())
                .env("TMPDIR", path)
                .env("CONNECT_CASE", case)
                .args(["--ignored", "--exact", GATEWAY, "--nocapture"]);
            cmd
        } else {
            let remote = env::var("CONNECT_DIR").unwrap();
            let suffix = remote.strip_prefix("/tmp/connect-lab.").unwrap();
            assert!(suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()));
            let mut cmd = Command::new(env::var("CONNECT_SSH").unwrap());
            cmd.arg(format!(
            "CONNECT_BIND={there} CONNECT_CLIENT={client} CONNECT_OWNER={owner} TMPDIR={remote}/work CONNECT_CASE={case} timeout 45 \
            chroot --userspec=65534:65534 --groups=65534 / \
            {remote}/probe --ignored --exact {GATEWAY} --nocapture"
        ));
            cmd
        }
    };
    let mut child = command(case)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut clients = Vec::new();
    let mut ticket = None;
    let mut laptop = None;
    let mut both = false;
    let mut began = false;
    let mut ended = false;
    let mut reaped = false;
    let mut echoes = 0;
    let mut checked = false;

    let mut input = child.stdin.take();
    let mut done = false;
    let mut reserved = false;
    let mut sequence = 0u64;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        let Some(request) = line.strip_prefix("RX ") else {
            continue;
        };
        let request = if let Some(raw) = request.strip_prefix("rpc ") {
            sequence += 1;
            raw.strip_prefix(&format!("{owner} {sequence} ")).unwrap()
        } else {
            assert!(matches!(request, "done" | "orphan") || request.starts_with("reaped "));
            request
        };
        let fields = request.split_whitespace().collect::<Vec<_>>();
        let reply = match fields.as_slice() {
            ["orphan"] => {
                assert!(case == "orphan" && began && !ended);
                replacement::replace(command("replace"), &db, owner, ticket.unwrap(), true);
                assert!(db.claim(owner).is_err());
                continue;
            }
            ["reaped", epoch] => {
                assert!(case == "abandon" && began && !ended && !reaped);
                assert_eq!(epoch.parse::<u64>().unwrap(), owner);
                reaped = true;
                continue;
            }
            ["done"] => {
                done = true;
                continue;
            }
            ["head"] if case == "offline" => {
                drop(input.take());
                continue;
            }
            ["open", n, port] => {
                let n = n.parse().unwrap();
                socket
                    .connect((there, port.parse::<u16>().unwrap()))
                    .unwrap();
                let udp = socket.try_clone().unwrap();
                let name = case.to_owned();
                clients.push(thread::spawn(move || flights::client(udp, n, &name)));
                "ready".into()
            }
            ["begin"] => {
                assert!(checked && !began);
                began = true;
                let key = ticket.unwrap();
                let start = db.call_at(
                    owner,
                    match &app {
                        Some(a) => Request::External(policy().head(), key, a.id),
                        None => Request::Begin(policy().head(), key),
                    },
                );
                if case == "late" {
                    assert!(start.is_err());
                    "denied".into()
                } else {
                    start.unwrap();
                    if let Some(a) = &app {
                        assert_eq!(a.run("queue", owner, key), 1);
                    }
                    if matches!(case, "drain" | "abandon" | "orphan" | "gateway-loss") {
                        assert_eq!(
                            db.claim(owner).unwrap_err().kind(),
                            io::ErrorKind::WouldBlock
                        );
                    }
                    if case == "revoke-drain" {
                        assert_eq!(
                            db.advance(policy().head(), revoked().head())
                                .unwrap_err()
                                .kind(),
                            io::ErrorKind::WouldBlock
                        );
                        assert!(db.current().unwrap() == policy().head());
                    }
                    "held".into()
                }
            }
            ["laptop-begin"] => {
                assert!(case == "stream" && began && !ended && !both);
                db.call_at(owner, Request::Begin(policy().head(), laptop.unwrap()))
                    .unwrap();
                both = true;
                assert_eq!(
                    db.claim(owner).unwrap_err().kind(),
                    io::ErrorKind::WouldBlock
                );
                "held".into()
            }
            ["laptop-end"] => {
                assert!(both && ended);
                db.call_at(owner, Request::End(laptop.take().unwrap()))
                    .unwrap();
                db.claim(owner).unwrap();
                "released".into()
            }
            ["end"] => {
                assert!(began && !ended);
                db.call_at(owner, Request::End(ticket.unwrap())).unwrap();
                ended = true;
                if case == "stream" {
                    assert!(both && laptop.is_some());
                    assert!(db.claim(owner).is_err());
                    assert_eq!(db.epoch, owner);
                }
                if case == "drain" {
                    db.claim(owner).unwrap();
                }
                if case == "revoke-drain" {
                    db.advance(policy().head(), revoked().head()).unwrap();
                    assert!(db.current().unwrap() == revoked().head());
                    assert!(
                        db.call(Request::Begin(policy().head(), ticket.unwrap()))
                            .is_err()
                    );
                }
                "released".into()
            }
            ["check"] => {
                assert!(reserved && !checked);
                checked = true;
                if case == "disconnect" {
                    drop(input.take());
                    continue;
                }
                if case == "takeover" {
                    db.claim(owner).unwrap();
                }
                if case == "retire" {
                    db.advance(policy().head(), revoked().head()).unwrap();
                }
                let h = db.current().unwrap();
                assert!(snapshot(&h.revision.to_string()).head() == h);
                let approval = format!("{} {}", db.epoch, h.revision);
                if case == "late" {
                    db.claim(owner).unwrap();
                }
                approval
            }
            ["head"] => {
                let head = db.current().unwrap();
                let rev = head.revision.to_string();
                assert!(snapshot(&rev).head() == head);
                rev
            }
            ["consume", rev, grant, n] => {
                assert_eq!(owner, db.epoch);
                let who = Identity {
                    server: SERVER,
                    generation: 1,
                    installation: match *grant {
                        "phone" => PHONE,
                        "laptop" => LAPTOP,
                        _ => panic!(),
                    },
                    service: "selah".into(),
                    user: "alice".into(),
                };
                let ok = db
                    .consume(snapshot(rev).head(), &who, [n.parse().unwrap(); 32])
                    .unwrap();
                if ok && who.installation == PHONE {
                    assert!(
                        ticket
                            .replace(scope(&who, [n.parse().unwrap(); 32]))
                            .is_none()
                    );
                }
                if case == "stream" && ok && who.installation == LAPTOP {
                    assert!(
                        laptop
                            .replace(scope(&who, [n.parse().unwrap(); 32]))
                            .is_none()
                    );
                }
                reserved |= ok;
                if case == "lost" {
                    assert!(ok && input.take().is_some());
                    continue;
                }
                if ok { "yes".into() } else { "no".into() }
            }
            _ => panic!("unexpected fixture request"),
        };
        let tag = if case == "stale-reply" && request == "check" {
            sequence - 1
        } else {
            sequence
        };
        writeln!(input.as_mut().unwrap(), "{owner} {tag} {reply}").unwrap();
    }
    let status = child.wait().unwrap();
    if case == "gateway-loss" {
        assert_eq!(status.code(), Some(77));
        let key = ticket.unwrap();
        let app = app.unwrap();
        drop(db);
        db = Witness::open(dir).unwrap();
        assert_eq!(
            db.claim(owner).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        // Discard the first fence reply. Never consult the old gateway again.
        let _lost = app.fence(owner);
        let proof = app.fence(owner);
        assert_eq!(app.run("commit", owner, key), 0);
        db.call_at(owner, Request::Transfer(proof)).unwrap();
        drop(db);
        db = Witness::open(dir).unwrap();
        assert!(db.call_at(owner, Request::Current).is_err());
        db.claim(owner + 1).unwrap();
        assert!(!db.call(Request::Consume(policy().head(), key)).unwrap().1);
        assert_eq!(app.run("inspect", owner, key), 0);
    } else if case == "orphan" {
        assert_eq!(status.code(), Some(75));
        let key = ticket.unwrap();
        drop(db);
        db = Witness::open(dir).unwrap();
        assert!(db.claim(owner).is_err());
        replacement::replace(command("replace"), &db, owner, key, false);
        drop(db);
        db = Witness::open(dir).unwrap();
        assert!(db.call_at(owner, Request::Current).is_err());
        assert!(db.claim(owner).is_err());
        db.claim(owner + 1).unwrap();
        assert!(!db.call(Request::Consume(policy().head(), key)).unwrap().1);
    } else if case == "abandon" {
        assert!(status.success() && reaped && !done);
        let key = ticket.unwrap();
        drop(db);
        db = Witness::open(dir).unwrap();
        assert!(db.claim(owner).is_err());
        db.call_at(owner, Request::Reaped(key)).unwrap();
        db.claim(owner).unwrap();
        assert!(!db.call(Request::Consume(policy().head(), key)).unwrap().1);
    } else if case == "retire" {
        assert_eq!(status.code(), Some(73));
        assert!(!done);
    } else {
        assert!(status.success() && done);
    }
    if case == "retire" {
        assert!(reserved && db.current().unwrap() == revoked().head());
    }
    for handle in clients {
        echoes += usize::from(handle.join().unwrap());
    }
    // The client leaves this socket open after its last expected record.
    // Reject any unexpected queued traffic, including echoes on denied paths.
    socket.set_nonblocking(true).unwrap();
    assert_eq!(
        socket.recv(&mut [0; 1201]).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(both, case == "stream");
    assert!(laptop.is_none());
    if case == "damaged" {
        assert!(reserved);
    }
    let success = matches!(
        case,
        "fresh" | "restart" | "drain" | "revoke-drain" | "stream"
    );
    assert_eq!(
        began,
        success
            || matches!(
                case,
                "late" | "cancel-held" | "abandon" | "orphan" | "gateway-loss"
            )
    );
    assert_eq!(ended, success || case == "cancel-held");
    if matches!(case, "lost" | "offline" | "disconnect") {
        assert!(input.is_none());
    }
    assert_eq!(echoes, usize::from(success));
    assert_eq!(
        checked,
        began
            || matches!(
                case,
                "retire" | "disconnect" | "cancel" | "takeover" | "stale-reply"
            )
    );
    println!("passed {case}");
    db.epoch
}

#[test]
#[ignore = "requires pinned SSH wrapper and disposable directory"]
fn driver() {
    exercise(None);
}

#[test]
fn separate_processes() {
    let local = Scratch::new();
    exercise(Some(&local.0));
}

fn exercise(local: Option<&Path>) {
    let dir = Scratch::new();
    Witness::provision(&dir.0, policy().head(), 15).unwrap();
    let mut previous = 0;
    for case in [
        "fresh",
        "lost",
        "restart",
        "offline",
        "cancel",
        "takeover",
        "disconnect",
        "damaged",
        "stale-reply",
        "late",
        "cancel-held",
        "abandon",
        "orphan",
        "stream",
        "drain",
        "retire",
        "updated",
        "rollback",
        "recover",
    ] {
        previous = trial(&dir.0, case, local, previous);
    }
    // Separate authority for a retirement that races an issued permit.
    let second = Scratch::new();
    Witness::provision(&second.0, policy().head(), 2).unwrap();
    previous = 0;
    for case in ["fresh", "revoke-drain", "updated"] {
        previous = trial(&second.0, case, local, previous);
    }

    let third = Scratch::new();
    Witness::provision(&third.0, policy().head(), 4).unwrap();
    previous = trial(&third.0, "fresh", local, 0);
    previous = trial(&third.0, "gateway-loss", local, previous);
    let mut witness = Witness::open(&third.0).unwrap();
    witness.claim(previous).unwrap();
    let clean =
        Registry::restore(SERVER, 32.try_into().unwrap(), policy(), Box::new(witness)).unwrap();
    assert!(!spend(&clean, PHONE, 17));
    assert!(spend(&clean, PHONE, 18));
}

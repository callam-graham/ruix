// Private application pilot. One authenticated SSH byte stream is bound to
// one gateway owner. Administrative actions never arrive on that stream.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::Duration,
};
mod media;
mod peer;

fn config(name: &str) -> String {
    env::var(name).unwrap()
}
fn save(name: &str, bytes: &[u8]) {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(name)
        .unwrap();
    f.write_all(bytes).unwrap();
    f.sync_all().unwrap();
    File::open(".").unwrap().sync_all().unwrap();
}
fn read(name: &str) -> Zeroizing<Vec<u8>> {
    assert!(fs::symlink_metadata(name).unwrap().is_file());
    let f = File::open(name).unwrap();
    let m = f.metadata().unwrap();
    assert!(
        m.is_file()
            && m.mode() & 0o777 == 0o600
            && m.nlink() == 1
            && m.uid() == fs::metadata(".").unwrap().uid()
            && m.len() <= 4096
    );
    let mut bytes = Zeroizing::new(Vec::new());
    f.take(4097).read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len() as u64, m.len());
    bytes
}
fn key(i: usize) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(read(["phone", "laptop"][i]).as_slice().try_into().unwrap())
}
fn policy_at(rev: u64) -> Policy {
    assert!(matches!(rev, 1 | 2));
    let mut p = Policy::new(SERVER, rev);
    for (i, who) in [PHONE, LAPTOP].into_iter().enumerate() {
        if i == 0 && rev == 2 {
            p.retire(who, read("retired-hash").as_slice().try_into().unwrap())
                .unwrap();
        } else {
            let secret = key(i);
            p.insert(
                Credential::new(SERVER, 1, who, "selah".into(), *secret).unwrap(),
                "alice".into(),
            )
            .unwrap();
        }
    }
    p
}
#[test]
#[ignore = "fresh private directory only"]
fn provision() {
    for name in ["phone", "laptop"] {
        let mut secret = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *secret).unwrap();
        save(name, &*secret);
    }
    assert!(*key(0) != *key(1));
    save("retired-hash", &Sha256::digest(*key(0)));
    for n in [1, 2] {
        save(&format!("head{n}"), &policy_at(n).head().digest);
    }
}

fn head(revision: u64) -> PolicyHead {
    PolicyHead {
        revision,
        digest: read(&format!("head{revision}"))
            .as_slice()
            .try_into()
            .unwrap(),
    }
}
fn line(input: &mut impl BufRead) -> io::Result<String> {
    let mut s = String::new();
    input.take(512).read_line(&mut s)?;
    if !s.ends_with('\n') || s.len() >= 512 {
        return Err(invalid());
    }
    s.pop();
    Ok(s)
}
// libtest emits a preamble before entering the ignored role.
fn frame(input: &mut impl BufRead) -> io::Result<String> {
    for _ in 0..4 {
        let l = line(input)?;
        if let Some(s) = l.strip_prefix("P1 ") {
            return Ok(s.to_owned());
        }
        if !matches!(l.as_str(), "" | "running 1 test") {
            return Err(invalid());
        }
    }
    Err(invalid())
}
fn emit(s: &str) {
    println!("P1 {s}");
    io::stdout().flush().unwrap();
}
fn owner() -> u64 {
    config("PILOT_OWNER").parse().unwrap()
}

#[test]
#[ignore = "local independent witness with pinned gateway pipe"]
fn witness() {
    let path = Path::new(".");
    let owner = owner();
    let initial = head(1);
    let retired = head(2);
    if owner == 1 {
        Witness::provision(path, initial, 128).unwrap();
    }
    let mut db = Witness::open(path).unwrap();
    db.claim(owner.checked_sub(1).unwrap()).unwrap();
    let mut input = io::stdin().lock();
    let mut held = None;
    let mut pending = false;
    let mut sequence = 0;
    loop {
        let Ok(raw) = frame(&mut input) else { return };
        let mut fields = raw.split(' ');
        let epoch = fields.next().unwrap().parse().unwrap();
        let number = fields.next().unwrap().parse().unwrap();
        sequence = super::super::super::accept_reply(owner, epoch, sequence, number);
        assert_ne!(sequence, 0);
        let op = fields.next().unwrap();
        let rev = db.current().unwrap();
        assert!(rev == initial || rev == retired);
        if rev == initial && Path::new("retire").try_exists().unwrap() && !pending {
            match db.advance(initial, retired) {
                Ok(()) => eprintln!("RETIRED"),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pending = true,
                Err(e) => panic!("{e}"),
            }
        }
        let current = db.current().unwrap();
        let args: Vec<_> = fields.collect();
        let result = match (op, args.as_slice()) {
            ("ready", []) => if Path::new("armed").try_exists().unwrap() {
                "yes"
            } else {
                "no"
            }
            .to_owned(),
            ("poll", []) => if Path::new("stop").try_exists().unwrap() {
                "stop"
            } else {
                "run"
            }
            .to_owned(),
            ("head", []) => format!("{} {}", current.revision, hex(&current.digest)),
            ("consume" | "begin" | "live" | "end", [idx, id, revision]) => {
                let who = match *idx {
                    "0" => PHONE,
                    "1" => LAPTOP,
                    _ => panic!(),
                };
                let session = decode(id).unwrap();
                let ticket = scope(
                    &Identity {
                        server: SERVER,
                        installation: who,
                        generation: 1,
                        service: "selah".into(),
                        user: "alice".into(),
                    },
                    session,
                );
                let matching = revision.parse::<u64>().unwrap() == current.revision;
                let enabled = matching && !pending && (who == LAPTOP || current == initial);
                let ok = match op {
                    "consume" => enabled && db.call(Request::Consume(current, ticket)).unwrap().1,
                    "begin" if enabled && held.is_none() => {
                        db.call(Request::Begin(current, ticket)).unwrap();
                        held = Some(ticket);
                        true
                    }
                    "live" => enabled && held == Some(ticket),
                    "end" if matching && held == Some(ticket) => {
                        db.call(Request::End(ticket)).unwrap();
                        held = None;
                        if pending {
                            db.advance(initial, retired).unwrap();
                            pending = false;
                            eprintln!("RETIRED");
                        }
                        true
                    }
                    _ => false,
                };
                if op == "consume" && enabled && !ok {
                    eprintln!("REPLAY");
                }
                if ok { "yes" } else { "no" }.to_owned()
            }
            _ => panic!("invalid witness operation"),
        };
        emit(&format!("{owner} {sequence} {result}"));
        if result == "stop" {
            return;
        }
    }
}
fn decode(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut id = [0; 32];
    for (i, v) in id.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(id)
}
fn hex(id: &[u8]) -> String {
    id.iter().map(|v| format!("{v:02x}")).collect()
}

struct Rpc {
    reader: std::sync::Mutex<(u64, mpsc::Receiver<String>)>,
}
impl Rpc {
    fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(s) = frame(&mut input) {
                if tx.send(s).is_err() {
                    break;
                }
            }
        });
        Self {
            reader: std::sync::Mutex::new((0, rx)),
        }
    }
    fn call(&self, msg: &str) -> String {
        let mut state = self.reader.lock().unwrap();
        let next = state.0.checked_add(1).unwrap();
        emit(&format!("{} {next} {msg}", owner()));
        let Ok(reply) = state.1.recv_timeout(Duration::from_secs(5)) else {
            // Uncertain state is terminal. Leave any permit in the ledger.
            eprintln!("WITNESS-OFFLINE");
            std::process::exit(78)
        };
        let checked = read_reply(format!("{reply}\n").as_bytes(), owner(), state.0).unwrap();
        state.0 = next;
        checked
    }
}
struct Service(std::sync::Arc<Rpc>);
impl Authority for Service {
    fn current(&self) -> io::Result<PolicyHead> {
        let reply = self.0.call("head");
        let (rev, digest) = reply.split_once(' ').ok_or_else(invalid)?;
        let head = policy_at(rev.parse().map_err(|_| invalid())?).head();
        if decode(digest) != Some(head.digest) {
            return Err(invalid());
        }
        // The remaining policy needs only the retired key fingerprint.
        if head.revision == 2 && Path::new("phone").try_exists()? {
            fs::remove_file("phone")?;
            File::open(".")?.sync_all()?;
        }
        Ok(head)
    }
    fn advance(&self, _: PolicyHead, _: PolicyHead) -> io::Result<()> {
        Err(invalid())
    }
    fn consume(&self, expected: PolicyHead, who: &Identity, id: [u8; 32]) -> io::Result<bool> {
        if who.server != SERVER
            || who.service != "selah"
            || who.user != "alice"
            || who.generation != 1
            || policy_at(expected.revision).head() != expected
        {
            return Ok(false);
        }
        let i = [PHONE, LAPTOP]
            .iter()
            .position(|x| *x == who.installation)
            .ok_or_else(invalid)?;
        Ok(self
            .0
            .call(&format!("consume {i} {} {}", hex(&id), expected.revision))
            == "yes")
    }
}

#[test]
#[ignore = "inspect the pilot store after an interrupted stream"]
fn stranded() {
    let mut db = Witness::open(Path::new(".")).unwrap();
    assert_eq!(
        db.claim(owner()).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(db.call_at(owner(), Request::Current).unwrap().0 == head(2));
    println!("FENCE-PRESERVED");
}

#[test]
fn frames_reject_truncation_and_surplus() {
    assert!(frame(&mut &b"P1 1 1 head"[..]).is_err());
    assert!(frame(&mut &b"running 1 test\nP1 2 1 head\n"[..]).is_ok());
    assert!(frame(&mut format!("P1 {}\n", "a".repeat(512)).as_bytes()).is_err());
    assert!(decode(&"z".repeat(64)).is_none());
}

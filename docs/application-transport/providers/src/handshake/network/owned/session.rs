// Draft 1 only. One process drives both connected loopback sockets.
use super::*;

struct Pair {
    udp: [UdpSocket; 2],
    lanes: Option<[Direction; 2]>,
    budget: Budget,
    committed: bool,
    fault: String,
}
pub(in crate::handshake::network) fn lane(
    secret: &Secret,
    id: [u8; 32],
    server: bool,
) -> Direction {
    lane_for([4; 16], secret, id, server)
}
pub(in crate::handshake::network) fn lane_for(
    installation: [u8; 16],
    secret: &Secret,
    id: [u8; 32],
    server: bool,
) -> Direction {
    let hash = Sha256::digest(second::context_for(installation, id));
    let label = if server {
        b"server envelope"
    } else {
        b"client envelope"
    };
    let key = expand(&extract_key(&hash, &**secret), label, &hash);
    let mut prefix = vec![3, u8::from(server)];
    prefix.extend(installation);
    prefix.extend(1u64.to_be_bytes());
    prefix.extend(id);
    // Client numbers 1 and 2 belong to the opening.
    let mut slots = [0; 64];
    if !server {
        slots[1] = 1;
        slots[2] = 2;
    }
    let sent = if server { 0 } else { 2 };
    Direction {
        prefix,
        key,
        slots,
        sent,
        high: sent,
        consumed: 0,
    }
}
impl Pair {
    fn new(fault: &str) -> Self {
        let udp = [0, 1].map(|_| UdpSocket::bind(("127.0.0.1", 0)).unwrap());
        for i in 0..2 {
            udp[i].connect(udp[1 - i].local_addr().unwrap()).unwrap();
            udp[i]
                .set_read_timeout(Some(Duration::from_millis(200)))
                .unwrap();
        }
        Self {
            udp,
            lanes: None,
            budget: Budget::default(),
            committed: false,
            fault: fault.into(),
        }
    }
    fn transmit(&mut self, i: usize, bytes: &[u8], drop: bool) -> Result<Vec<u8>> {
        if !drop {
            self.udp[i].send(bytes).map_err(|_| ())?;
        }
        let mut buf = [0; 1201];
        let n = self.udp[1 - i].recv(&mut buf).map_err(|_| ())?;
        Ok(buf[..n].to_vec())
    }
    fn packet(&mut self, i: usize, raw: &[u8], drop: bool) -> Result<Vec<u8>> {
        if !self.committed {
            return Err(());
        }
        let p = self.lanes.as_mut().ok_or(())?[i].seal(raw)?;
        if i == 1 {
            self.budget.spend(p.len())?;
        }
        let wire = self.transmit(i, &p, drop)?;
        let received =
            authenticate(&mut self.lanes.as_mut().ok_or(())?[i], &wire, |_| true).ok_or(())?;
        if i == 0 {
            self.budget.credit = credit(
                self.budget.credit,
                wire.len() as u64,
                false,
                self.budget.confirmed,
            )
            .ok_or(())?;
        }
        Ok(received.to_vec())
    }
    // Stop and wait for a receipt bound to this exact ciphertext. Each
    // retry rewraps the original record, never invoking AEAD twice.
    fn control(
        &mut self,
        i: usize,
        tx: &mut Channel,
        rx: &mut Channel,
        now: &impl Fn() -> u64,
        data: Option<&[u8]>,
        fault: &str,
    ) -> Result<usize> {
        let mut frame = vec![3];
        frame.extend(tx.seal(now(), true, data)?);
        let mut delivered = None;
        for attempt in 0..3 {
            let Ok(record) = self.packet(i, &frame, attempt == 0 && fault == "close") else {
                continue;
            };
            if record.first() != Some(&3) {
                return Err(());
            }
            let digest = Sha256::digest(&record);
            if let Some(previous) = delivered {
                if previous != digest {
                    return Err(());
                }
            } else {
                let plain = rx.open(now(), true, &record[1..])?;
                if plain.as_ref().map(|p| p.as_slice()) != data {
                    return Err(());
                }
                delivered = Some(digest);
            }
            let mut ack = vec![4];
            ack.extend(digest);
            if let Ok(receipt) = self.packet(1 - i, &ack, attempt == 0 && fault == "receipt")
                && receipt.first() == Some(&4)
                && receipt[1..] == Sha256::digest(&frame)[..]
            {
                return Ok(attempt);
            }
        }
        Err(())
    }
}
impl Route for Pair {
    fn session(&self) -> u64 {
        unreachable!()
    }
    fn opening(&mut self, _: &Secret, _: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]> {
        Err(())
    }
    fn random_pair(&mut self, mut pair: [Vec<u8>; 2]) -> Result<[Vec<u8>; 2]> {
        if self.fault == "invalid" {
            pair[1][100] ^= 1;
        }
        for p in &mut pair {
            *p = self.transmit(0, p, false)?;
        }
        Ok(pair)
    }
    fn commit(&mut self) -> Result<()> {
        Err(())
    }
    fn random_ready(&mut self, secret: &Secret, id: [u8; 32]) -> Result<()> {
        self.lanes = Some([lane(secret, id, false), lane(secret, id, true)]);
        self.committed = true;
        self.budget.credit = 1447;
        Ok(())
    }
    fn deliver(&mut self, server: bool, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for part in bytes.chunks(1102) {
            let drop = self.fault == "setup" && server;
            out.extend(self.packet(server.into(), part, drop)?);
        }
        Ok(out)
    }
}

#[test]
#[ignore = "use session.py inside an isolated network namespace"]
fn draft_one_udp() {
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .count(),
        1
    );
    let case = std::env::var("SESSION_CASE").unwrap();
    let root = Scratch::new();
    let mut commit = freshness::persistent::laboratory_ledger(&root.0);
    let mut secret = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *secret).unwrap();
    let start = Instant::now();
    let mut first = None;
    for attempt in 0..2 {
        let mut id = [0; 32];
        getrandom::fill(&mut id).unwrap();
        if let Some(old) = first {
            assert_ne!(old, id);
            assert!(!commit(old));
        }
        first = Some(id);
        let mut pair = Pair::new(if attempt == 0 { &case } else { "" });
        let mut draws = 0;
        let outcome = profile(
            Fault::None,
            |buf| {
                draws += 1;
                if draws == 1 {
                    buf.copy_from_slice(&*secret);
                    Ok(())
                } else {
                    getrandom::fill(buf).map_err(|_| ())
                }
            },
            &mut Run {
                observer: &mut |_, _| {},
                route: Some(&mut pair),
            },
            Some(RandomOpening {
                id,
                commit: &mut commit,
            }),
        );
        if case == "invalid" {
            assert!(outcome.is_err() && !pair.committed && draws == 4);
            assert!(pair.lanes.is_none());
            println!("session invalid silent");
            return;
        }
        if case == "setup" && attempt == 0 {
            assert!(outcome.is_err() && pair.committed);
            assert_eq!(pair.lanes.unwrap()[1].sent, 1);
            continue;
        }
        let (mut a, mut b) = outcome.unwrap();
        assert_eq!(pair.budget.credit, 96);
        pair.budget.confirmed = true;
        let now = || 5 + start.elapsed().as_millis() as u64;
        let setup = now() - 5;
        pair.control(0, &mut a, &mut b, &now, Some(b"stream"), "")
            .unwrap();
        let stats = Bulk {
            sockets: &pair.udp,
            lanes: pair.lanes.as_mut().unwrap(),
            cap: 64,
            paced: case != "unpaced",
            wide: true,
        }
        .run(&mut a, &mut b, now, &case);
        for s in &pair.udp {
            s.set_nonblocking(false).unwrap();
        }
        let repeats = pair.control(1, &mut b, &mut a, &now, None, &case).unwrap();
        assert_eq!(
            repeats,
            usize::from(matches!(case.as_str(), "close" | "receipt"))
        );
        pair.control(0, &mut a, &mut b, &now, None, "").unwrap();
        assert!(a.keys.is_none() && b.keys.is_none());
        let Stats {
            got,
            rate,
            gap,
            peak,
            retries,
            losses,
            ..
        } = stats;
        println!(
            "session {case} {setup} {got} {rate:.3} {gap} {peak} {losses} {retries} {repeats}"
        );
        return;
    }
    panic!("attempts exhausted")
}

use super::super::super::super::{application_step, drive};
use super::*;
use crate::handshake::{
    self as hs, Channel, Fault, Peer, Secret, X25519_BASEPOINT_BYTES, network::FlightSocket,
    second, selected, x25519,
};
use std::net::{SocketAddrV4, UdpSocket};
use std::sync::Arc;

fn coins<const N: usize>() -> Zeroizing<[u8; N]> {
    let mut x = Zeroizing::new([0; N]);
    getrandom::fill(&mut *x).unwrap();
    x
}
fn bind() -> UdpSocket {
    let ip: Ipv4Addr = config("PILOT_BIND").parse().unwrap();
    assert!(ip.is_private() || ip.is_loopback());
    super::super::flights::bind(ip)
}
fn connect(socket: &UdpSocket, addr: &str) {
    let remote: SocketAddrV4 = addr.parse().unwrap();
    assert!(remote.ip().is_private() || remote.ip().is_loopback());
    socket.connect(remote).unwrap();
}

fn initiate(
    socket: &UdpSocket,
    who: Installation,
    secret: &Secret,
    opening: &mut Option<[Vec<u8>; 2]>,
) -> hs::Result<(FlightSocket, Channel)> {
    let id = *coins();
    let mut peer = Peer::new(true, secret, second::context_for(who.0, id));
    let (dk, ek) = selected::generate(&coins());
    let x = coins();
    let mut m1 = coins::<32>().to_vec();
    m1.extend(ek);
    m1.extend(x25519(*x, X25519_BASEPOINT_BYTES));
    let raw = hs::send(&mut peer, 1, &m1, Fault::None)?;
    let pair = second::packets_for(who.0, secret, id, &raw);
    for pkt in &pair {
        socket.send(pkt).map_err(|_| ())?;
    }
    *opening = Some(pair);
    let mut wire = FlightSocket::scoped(socket.try_clone().unwrap(), who.0, secret, id, false);
    let m2 = hs::receive(&mut peer, 2, wire.receive(1155)?, None, Fault::None)?;
    let ss = selected::decapsulate(dk, &m2[32..1120])?;
    let hs = peer.extract(ss.as_slice(), x, &m2[1120..])?;
    use hmac::Mac;
    let tag = peer
        .finished(&hs, b"client finished")
        .finalize()
        .into_bytes();
    wire.send(&hs::send(&mut peer, 3, &tag, Fault::None)?)?;
    let check = peer.finished(&hs, b"server finished");
    hs::receive(&mut peer, 4, wire.receive(35)?, Some(check), Fault::None)?;
    Ok((wire, peer.traffic(hs, true)))
}

#[test]
#[ignore = "long-lived private UDP client"]
fn client() {
    let idx: usize = config("PILOT_INDEX").parse().unwrap();
    let who = [PHONE, LAPTOP][idx];
    let secret = key(idx);
    let socket = bind();
    let mut input = io::stdin().lock();
    let mut opening = None;
    emit(&format!("BOUND {}", socket.local_addr().unwrap()));
    while let Ok(cmd) = line(&mut input) {
        let (op, addr) = cmd.split_once(' ').unwrap();
        connect(&socket, addr);
        if op == "connect" {
            emit("CONNECTED");
            let mut b = [0; 2];
            assert_eq!(socket.recv(&mut b).unwrap(), 1);
            assert_eq!(b[0], 1);
            emit("READY");
            continue;
        }
        if op == "replay" {
            for packet in opening.as_ref().unwrap() as &[Vec<u8>; 2] {
                socket.send(packet).unwrap();
            }
            let err = socket.recv(&mut [0; 1201]).unwrap_err();
            assert!(matches!(
                err.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ));
            emit("SILENT");
            continue;
        }
        let Ok((mut wire, mut ch)) = initiate(&socket, who, &secret, &mut opening) else {
            emit("DENIED");
            continue;
        };
        let mut hash = Sha256::new();
        for n in 0..=16u8 {
            if op == "pause" && n == 4 {
                emit("PAUSED");
                assert_eq!(line(&mut input).unwrap(), "continue");
            }
            let service = if op == "wrong" { 2 } else { 1 };
            let time = 5 + u64::from(n) * 2;
            wire.send(&ch.seal(time, true, Some(&[service, n])).unwrap())
                .unwrap();
            let Ok(raw) = wire.receive(if n == 16 { 28 } else { 539 }) else {
                emit(&format!("STOPPED {n}"));
                break;
            };
            let data = ch.open(time + 1, true, &raw).unwrap().unwrap();
            if n == 16 {
                assert_eq!(data.as_slice(), [1]);
                emit(&format!("MEDIA {}", hex(&hash.finalize())));
                break;
            }
            hash.update(data.as_slice());
        }
    }
}

fn serve(socket: &UdpSocket, pair: [Vec<u8>; 2], i: usize, rpc: &Arc<Rpc>) -> hs::Result<()> {
    let who = [PHONE, LAPTOP][i];
    let service = Service(rpc.clone());
    let head = service.current().map_err(|_| ())?;
    if i == 0 && head.revision == 2 {
        eprintln!("RETIRED-GRANT");
        return Err(());
    }
    let secret = key(i);
    let r = Registry::restore(
        SERVER,
        32.try_into().unwrap(),
        policy_at(head.revision),
        Box::new(service),
    )
    .map_err(|_| ())?;
    let epoch = owner();
    let mut stage = 0;
    let (id, opening) = second::admit_for(who.0, &secret, &pair, |id| {
        let ok = r
            .consume_authenticated(SERVER, who, 1, "selah", id)
            .unwrap_or(false);
        stage = drive(stage, 1, ok, epoch, epoch);
        stage == 1
    })?;
    let mut wire = FlightSocket::scoped(socket.try_clone().unwrap(), who.0, &secret, id, true);
    let mut peer = Peer::new(false, &secret, second::context_for(who.0, id));
    let first = hs::receive(&mut peer, 1, opening, None, Fault::None)?;
    let (ct, ss) = selected::encapsulate(&first[32..1216], &coins())?;
    let y = coins();
    let mut m2 = coins::<32>().to_vec();
    m2.extend_from_slice(ct.as_slice());
    m2.extend(x25519(*y, X25519_BASEPOINT_BYTES));
    let hs = peer.extract(ss.as_slice(), y, &first[1216..])?;
    wire.send(&hs::send(&mut peer, 2, &m2, Fault::None)?)?;
    let check = peer.finished(&hs, b"client finished");
    let confirmed = hs::receive(&mut peer, 3, wire.receive(35)?, Some(check), Fault::None).is_ok();
    stage = drive(stage, 2, confirmed, epoch, epoch);
    if stage != 2 {
        return Err(());
    }
    use hmac::Mac;
    let tag = peer
        .finished(&hs, b"server finished")
        .finalize()
        .into_bytes();
    wire.send(&hs::send(&mut peer, 4, &tag, Fault::None)?)?;
    let mut ch = peer.traffic(hs, false);
    let ticket = format!("{i} {} {}", hex(&id), head.revision);
    let current = Service(rpc.clone()).current().map_err(|_| ())?;
    stage = drive(stage, 3, head == current, epoch, epoch);
    if stage != 3 {
        return Err(());
    }
    let held = rpc.call(&format!("begin {ticket}")) == "yes";
    stage = drive(stage, 4, held, epoch, epoch);
    if stage != 5 {
        return Err(());
    }
    let result = (|| {
        for n in 0..=16u8 {
            let time = 5 + u64::from(n) * 2;
            let msg = ch.open(time, true, &wire.receive(29)?)?.ok_or(())?;
            let [service, index] = msg.as_slice() else {
                return Err(());
            };
            let live = rpc.call(&format!("live {ticket}")) == "yes";
            if !application_step(stage, live, *service, *index, n) {
                if *service != 1 {
                    eprintln!("INVALID-SERVICE");
                }
                return Err(());
            }
            let data = media::block(n);
            wire.send(&ch.seal(time + 1, true, Some(&data))?)?;
        }
        Ok(())
    })();
    assert_eq!(rpc.call(&format!("end {ticket}")), "yes");
    result
}

#[test]
#[ignore = "persistent private gateway on pinned control pipe"]
fn gateway() {
    let _lock = DirectoryLock::acquire(Path::new(".")).unwrap();
    let rpc = Arc::new(Rpc::new());
    Service(rpc.clone()).current().unwrap();
    let sockets = [bind(), bind()];
    for (i, sock) in sockets.iter().enumerate() {
        connect(sock, &config(&format!("PILOT_CLIENT{i}")));
        eprintln!("BOUND {i} {}", sock.local_addr().unwrap());
    }
    while rpc.call("ready") != "yes" {
        thread::sleep(Duration::from_millis(20));
    }
    for sock in &sockets {
        sock.send(&[1]).unwrap();
    }
    // Deliberately serialize the two test clients on this dedicated worker.
    while rpc.call("poll") == "run" {
        for (i, sock) in sockets.iter().enumerate() {
            let mut buf = [0; 1201];
            sock.set_read_timeout(Some(Duration::from_millis(25)))
                .unwrap();
            let Ok(1200) = sock.recv(&mut buf) else {
                continue;
            };
            let first = buf[..1200].to_vec();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let Ok(247) = sock.recv(&mut buf) else {
                continue;
            };
            let _ = serve(sock, [first, buf[..247].to_vec()], i, &rpc);
        }
    }
}

// UDP carries every opening, confirmation and application record.
// The pinned control channel coordinates ports and witness operations.
use super::super::super::drive;
use super::{PHONE, Registry, SERVER, ask};
use crate::handshake::*;
use network::FlightSocket;
use std::{
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::mpsc,
    time::Duration,
};

pub(super) fn bind(ip: Ipv4Addr) -> UdpSocket {
    assert!(ip.is_private() || ip.is_loopback());
    let socket = UdpSocket::bind((ip, 0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket
}
fn coins<const N: usize>() -> Zeroizing<[u8; N]> {
    random(&mut |buf| getrandom::fill(buf).map_err(|_| ())).unwrap()
}

// Negative tests stop the client at the expected refusal point. The parent
// independently asserts witness transitions and the gateway result.
pub(super) fn client(socket: UdpSocket, n: u8, case: &str) -> bool {
    let secret = Secret::new([1; 32]);
    let mut ready = [0; 2];
    assert_eq!(socket.recv(&mut ready).unwrap(), 1);
    assert_eq!(ready[0], n);
    let id = [n; 32];
    let mut peer = Peer::new(true, &secret, second::context(id));
    let (dk, ek) = selected::generate(&coins());
    let x = coins();
    let mut m1 = coins::<32>().to_vec();
    m1.extend(ek);
    m1.extend(x25519(*x, X25519_BASEPOINT_BYTES));
    let opening = send(&mut peer, 1, &m1, Fault::None).unwrap();
    for packet in second::packets(&secret, id, &opening) {
        assert_eq!(socket.send(&packet).unwrap(), packet.len());
    }
    if case == "lost" || (case == "restart" && n < 3) {
        return false;
    }
    let mut wire = FlightSocket::new(socket, &secret, id, false);
    let m2 = receive(&mut peer, 2, wire.receive(1155).unwrap(), None, Fault::None).unwrap();
    let ss = selected::decapsulate(dk, &m2[32..1120]).unwrap();
    let hs = peer.extract(ss.as_slice(), x, &m2[1120..]).unwrap();
    let tag = peer
        .finished(&hs, b"client finished")
        .finalize()
        .into_bytes();
    wire.send(&send(&mut peer, 3, &tag, Fault::None).unwrap())
        .unwrap();
    let check = peer.finished(&hs, b"server finished");
    receive(
        &mut peer,
        4,
        wire.receive(35).unwrap(),
        Some(check),
        Fault::None,
    )
    .unwrap();
    let mut ch = peer.traffic(hs, true);
    let request = coins::<64>();
    let mut raw = ch.seal(5, true, Some(request.as_slice())).unwrap();
    if case == "damaged" {
        *raw.last_mut().unwrap() ^= 1;
    }
    wire.send(&raw).unwrap();
    if case == "stream" {
        super::stream::receive(&mut wire, &mut ch, request.as_slice());
        return true;
    }
    if !matches!(case, "fresh" | "restart" | "drain" | "revoke-drain") {
        return false;
    }
    let reply = wire.receive(raw.len()).unwrap();
    let got = ch.open(6, true, &reply).unwrap().unwrap();
    assert_eq!(got.as_slice(), request.as_slice());
    true
}

pub(super) fn echo(r: &Registry, n: u8) -> bool {
    let mut stage = 0;
    let owner = std::env::var("CONNECT_OWNER").unwrap().parse().unwrap();
    let secret = Secret::new([1; 32]);
    let ip = std::env::var("CONNECT_BIND").unwrap().parse().unwrap();
    let client: SocketAddrV4 = std::env::var("CONNECT_CLIENT").unwrap().parse().unwrap();
    assert!(client.ip().is_private() || client.ip().is_loopback());
    let udp = bind(ip);
    udp.connect(client).unwrap();
    assert_eq!(
        ask(&format!("open {n} {}", udp.local_addr().unwrap().port())).unwrap(),
        "ready"
    );
    udp.send(&[n]).unwrap();
    let read = || {
        let mut buf = [0; 1201];
        let len = udp.recv(&mut buf).unwrap();
        buf[..len].to_vec()
    };
    let pair = [read(), read()];
    let Ok((id, opening)) = second::admit(&secret, &pair, |id| {
        let ok = id == [n; 32]
            && r.consume_authenticated(SERVER, PHONE, 1, "selah", id)
                .unwrap_or(false);
        stage = drive(stage, 1, ok, owner, owner);
        stage == 1
    }) else {
        return false;
    };
    let mut wire = FlightSocket::new(udp, &secret, id, true);
    let mut peer = Peer::new(false, &secret, second::context(id));
    let first = receive(&mut peer, 1, opening, None, Fault::None).unwrap();
    let (ct, ss) = selected::encapsulate(&first[32..1216], &coins()).unwrap();
    let y = coins();
    let mut m2 = coins::<32>().to_vec();
    m2.extend_from_slice(ct.as_slice());
    m2.extend(x25519(*y, X25519_BASEPOINT_BYTES));
    let hs = peer.extract(ss.as_slice(), y, &first[1216..]).unwrap();
    wire.send(&send(&mut peer, 2, &m2, Fault::None).unwrap())
        .unwrap();
    let m3 = wire.receive(35).unwrap();
    let check = peer.finished(&hs, b"client finished");
    let confirmed = receive(&mut peer, 3, m3, Some(check), Fault::None).is_ok();
    stage = drive(stage, 2, confirmed, owner, owner);
    if stage != 2 {
        return false;
    }
    let tag = peer
        .finished(&hs, b"server finished")
        .finalize()
        .into_bytes();
    wire.send(&send(&mut peer, 4, &tag, Fault::None).unwrap())
        .unwrap();
    let raw = wire.receive(64 + 27).unwrap();
    let mut ch = peer.traffic(hs, false);
    let Ok(Some(data)) = ch.open(5, true, &raw) else {
        return false;
    };
    // Exactly one final read can be outstanding. Cancellation is local.
    // Even a valid witness response arriving after cancellation must fail.
    let rx = super::pending("check");
    let live = std::env::var("CONNECT_CASE").unwrap() != "cancel";
    if !live {
        stage = drive(stage, 0, false, owner, owner);
    }
    let Ok(Ok(state)) = rx.recv_timeout(Duration::from_secs(5)) else {
        return false;
    };
    let Some((epoch, head)) = state.split_once(' ') else {
        return false;
    };
    let Ok(epoch) = epoch.parse() else {
        return false;
    };
    if !live {
        assert_eq!((epoch, head), (owner, "1"));
    }
    stage = drive(stage, 3, head == "1", owner, epoch);
    if stage != 3 {
        return false;
    }
    // A successful check can already be stale. Acquire durably against
    // the live epoch and exact reservation before touching the backend.
    let rx = super::pending("begin");

    if std::env::var("CONNECT_CASE").unwrap() == "cancel-held" {
        stage = drive(stage, 0, false, owner, owner);
    }
    // An uncertain grant stays fenced. Never send a speculative release.
    let Ok(Ok(reply)) = rx.recv_timeout(Duration::from_secs(5)) else {
        return false;
    };
    let before = stage;
    stage = drive(stage, 4, reply == "held", owner, owner);
    if stage == 8 {
        return false;
    }
    if std::env::var("CONNECT_CASE").unwrap() == "orphan" {
        super::replacement::orphan(owner, id);
    }
    if std::env::var("CONNECT_CASE").unwrap() == "gateway-loss" {
        std::process::exit(77);
    }
    if std::env::var("CONNECT_CASE").unwrap() == "abandon" {
        std::process::exit(74);
    }
    let dispatch = before == 3 && stage == 5;
    let mut other = None;
    if dispatch {
        if std::env::var("CONNECT_CASE").unwrap() == "stream" {
            // The laptop exercises an independent registry grant and a
            // local handler. Keep it active across the entire phone stream.
            assert!(super::spend(r, super::LAPTOP, n));
            assert_eq!(ask("laptop-begin").unwrap(), "held");
            let (active, started) = mpsc::sync_channel(0);
            let (finish, done) = mpsc::sync_channel(0);
            let worker = std::thread::spawn(move || {
                active.send(()).unwrap();
                let request: Vec<u8> = done.recv_timeout(Duration::from_secs(20)).unwrap();
                request
            });
            started.recv_timeout(Duration::from_secs(5)).unwrap();
            other = Some((finish, worker));
            super::stream::send(&mut wire, &mut ch, &data);
        } else {
            let reply = ch.seal(6, true, Some(&data)).unwrap();
            wire.send(&reply).unwrap();
        }
        stage = drive(stage, 5, true, owner, owner);
    }
    assert_eq!(stage, 6);
    let released = ask("end").is_ok_and(|r| r == "released");
    assert_eq!(drive(stage, 6, released, owner, owner), 7);
    if let Some((finish, worker)) = other {
        let independent = coins::<64>();
        finish.send(independent.to_vec()).unwrap();
        assert_eq!(worker.join().unwrap(), independent.as_slice());
        assert_eq!(ask("laptop-end").unwrap(), "released");
    }
    dispatch
}

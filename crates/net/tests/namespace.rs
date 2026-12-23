//! ruix-net against the kernel: each test runs again in a user and network
//! namespace of its own (skipped, saying so, where those are not allowed).

use ruix_net::dhcp::{self, Reply};
use ruix_net::netlink::{Kind, Netlink};
use ruix_net::{config, setup};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const INSIDE: &str = "RUIX_NET_TEST_INSIDE";

/// Whether this is the run inside the namespace; otherwise makes it.
fn inside(test: &str) -> bool {
    if std::env::var_os(INSIDE).is_some() {
        return true;
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--nocapture"])
        .env(INSIDE, "1");
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    unsafe {
        command.pre_exec(move || {
            let flags = libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS;
            if libc::unshare(flags) != 0 {
                libc::_exit(77);
            }
            std::fs::write("/proc/self/setgroups", "deny")?;
            std::fs::write("/proc/self/uid_map", format!("0 {uid} 1"))?;
            std::fs::write("/proc/self/gid_map", format!("0 {gid} 1"))?;
            // sysfs shows the network namespace it is mounted in.
            let none = std::ptr::null();
            let sys = c"/sys".as_ptr();
            if libc::mount(
                none,
                c"/".as_ptr(),
                none,
                libc::MS_REC | libc::MS_PRIVATE,
                none.cast(),
            ) != 0
                || libc::mount(c"sysfs".as_ptr(), sys, c"sysfs".as_ptr(), 0, none.cast()) != 0
            {
                libc::_exit(77);
            }
            Ok(())
        });
    }
    let status = command.status().unwrap();
    if status.code() == Some(77) {
        eprintln!("SKIPPED {test}: user and network namespaces are not available");
    } else {
        assert!(status.success(), "{test} failed inside the namespace");
    }
    false
}

fn v4(net: &mut Netlink, name: &str) -> Vec<(IpAddr, u8)> {
    let index = net.link(name).unwrap().index;
    net.addresses()
        .unwrap()
        .into_iter()
        .filter(|a| a.index == index && a.address.is_ipv4())
        .map(|a| (a.address, a.prefix))
        .collect()
}

#[test]
fn a_configuration_is_applied_and_changed_and_undone() {
    if !inside("a_configuration_is_applied_and_changed_and_undone") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let resolv = dir.path().join("resolv.conf");
    let mut net = Netlink::open().unwrap();
    net.create("eth7", Kind::Veth { peer: "eth8" }).unwrap();
    let mac = net.link("eth7").unwrap().mac;
    let mac: Vec<String> = mac.iter().map(|b| format!("{b:02x}")).collect();
    let text = |address: &str| {
        config::parse(&format!(
            "interface lan {}\naddress lan {address}\nvlan iot lan 20\naddress iot 192.168.20.1/24\n\
             bridge br0 eth8\naddress br0 10.1.0.1/24\nmtu br0 1400\n\
             route 10.9.0.0/16 192.168.10.254\nroute default 10.1.0.9\nnameserver 192.0.2.53\n",
            mac.join(":")
        ))
        .unwrap()
    };
    let first = text("192.168.10.1/24");
    // Twice: a restart finds everything there.
    for _ in 0..2 {
        setup::up(&mut net, &first, &resolv).unwrap();
        assert_eq!(v4(&mut net, "lan"), [("192.168.10.1".parse().unwrap(), 24)]);
        assert_eq!(v4(&mut net, "iot"), [("192.168.20.1".parse().unwrap(), 24)]);
        assert!(net.link("br0").unwrap().up && net.link("lan").unwrap().up);
        assert!(net.link("eth7").is_err());
        let routes = net.routes().unwrap();
        let via = |g: &str| {
            let g: IpAddr = g.parse().unwrap();
            routes.iter().filter(|r| r.gateway == Some(g)).count()
        };
        assert_eq!((via("192.168.10.254"), via("10.1.0.9")), (1, 1));
    }
    assert_eq!(
        std::fs::read_to_string(&resolv).unwrap(),
        "nameserver 192.0.2.53\n"
    );
    let shown = setup::show(&mut net).unwrap();
    for line in [
        "  address 192.168.20.1/24\n",
        "route default via 10.1.0.9 dev br0\n",
        "route 10.9.0.0/16 via 192.168.10.254 dev lan\n",
    ] {
        assert!(shown.contains(line), "{shown}");
    }
    setup::up(&mut net, &text("192.168.10.2/25"), &resolv).unwrap_err(); // its gateway is outside
    assert_eq!(v4(&mut net, "lan"), [("192.168.10.2".parse().unwrap(), 25)]);
    setup::down(&mut net, &first);
    assert!(net.link("iot").is_err() && net.link("br0").is_err());
    assert!(v4(&mut net, "lan").is_empty() && !net.link("lan").unwrap().up);
}

struct Server {
    socket: UdpSocket,
    own: Ipv4Addr,
}

impl Server {
    /// The next request, within `seconds`: its type, transaction, client
    /// hardware address and ciaddr.
    fn next(&self, seconds: u64) -> Option<(u8, u32, [u8; 6], Ipv4Addr)> {
        self.socket
            .set_read_timeout(Some(Duration::from_secs(seconds)))
            .unwrap();
        let mut m = [0u8; 1500];
        let (n, _) = self.socket.recv_from(&mut m).ok()?;
        assert!(n >= 300);
        let ciaddr = <[u8; 4]>::try_from(&m[12..16]).unwrap();
        // The message type is the client's first option.
        assert_eq!(&m[240..242], &[53, 1]);
        Some((
            m[242],
            u32::from_be_bytes(m[4..8].try_into().unwrap()),
            m[28..34].try_into().unwrap(),
            ciaddr.into(),
        ))
    }
    fn send(&self, bytes: &[u8]) {
        self.socket
            .send_to(bytes, (Ipv4Addr::BROADCAST, 68))
            .unwrap();
    }
    fn answer(&self, kind: u8, to: (u32, [u8; 6]), ip: [u8; 4], lease: u32) {
        let own = self.own.octets();
        self.send(&dhcp::reply_bytes(
            kind,
            to.0,
            to.1,
            ip.into(),
            &[
                (54, &own),
                (51, &lease.to_be_bytes()),
                (1, &[255, 255, 255, 0]),
                (3, &own),
                (6, &[192, 0, 2, 53]),
            ],
        ));
    }
}

struct Killed(Child);
impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < until, "not within 10 seconds: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_lease_is_taken_renewed_and_survives_hostile_replies_and_a_restart() {
    if !inside("a_lease_is_taken_renewed_and_survives_hostile_replies_and_a_restart") {
        return;
    }
    // The client writes to /run/ruix/net.
    let dir = tempfile::tempdir().unwrap();
    let source = std::ffi::CString::new(dir.path().to_str().unwrap()).unwrap();
    std::fs::create_dir_all(dir.path().join("ruix/net")).unwrap();
    let none = std::ptr::null();
    let bound = unsafe {
        libc::mount(
            source.as_ptr(),
            c"/run".as_ptr(),
            none,
            libc::MS_BIND,
            none.cast(),
        )
    };
    assert_eq!(bound, 0, "bind /run: {}", std::io::Error::last_os_error());
    let mut net = Netlink::open().unwrap();
    net.create("eth0", Kind::Veth { peer: "srv" }).unwrap();
    let srv = net.link("srv").unwrap().index;
    net.set_up(srv, true).unwrap();
    let own = Ipv4Addr::new(10, 0, 0, 1);
    net.add_address(srv, own.into(), 24, None).unwrap();
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 67)).unwrap();
    socket.set_broadcast(true).unwrap();
    let name = b"srv\0";
    let bound = unsafe {
        use std::os::fd::AsRawFd;
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            name.as_ptr().cast(),
            name.len() as u32,
        )
    };
    assert_eq!(bound, 0);
    let server = Server { socket, own };
    // The client's end of the cable goes to a network namespace of its own;
    // the server's sockets stay in the first.
    let mut servers = net;
    let eth0 = servers.link("eth0").unwrap().index;
    let alone = unsafe {
        libc::unshare(libc::CLONE_NEWNET) == 0
            && libc::mount(
                c"sysfs".as_ptr(),
                c"/sys".as_ptr(),
                c"sysfs".as_ptr(),
                0,
                none.cast(),
            ) == 0
    };
    assert!(alone, "{}", std::io::Error::last_os_error());
    let here = std::fs::File::open("/proc/thread-self/ns/net").unwrap();
    servers.move_to(eth0, &here).unwrap();
    let mut net = Netlink::open().unwrap();
    let start = || {
        Killed(
            Command::new(env!("CARGO_BIN_EXE_ruix-net"))
                .args(["dhcp", "eth0"])
                .stdin(Stdio::null())
                .spawn()
                .unwrap(),
        )
    };
    let mut client = start();
    let (kind, xid, mac, _) = server.next(10).expect("a discover");
    assert_eq!(kind, dhcp::DISCOVER);

    // Hostile and mistaken answers: another transaction, another machine,
    // unusable addresses, cut and random messages.
    let good = dhcp::reply_bytes(
        dhcp::OFFER,
        xid,
        mac,
        [10, 0, 0, 66].into(),
        &[(54, &[10, 0, 0, 1])],
    );
    assert!(Reply::parse(&good).is_some());
    server.answer(dhcp::OFFER, (xid ^ 1, mac), [10, 0, 0, 66], 600);
    server.answer(dhcp::OFFER, (xid, [9; 6]), [10, 0, 0, 66], 600);
    server.answer(dhcp::OFFER, (xid, mac), [127, 0, 0, 1], 600);
    server.answer(dhcp::OFFER, (xid, mac), [10, 0, 0, 255], 600);
    for cut in (0..good.len()).step_by(7) {
        server.send(&good[..cut]);
    }
    for i in 0..200usize {
        let mut m = good.clone();
        let at = 236 + i % (m.len() - 236);
        m[at] ^= (i as u8).wrapping_mul(37) | 1;
        m[241] = 255;
        server.send(&m);
    }
    assert!(client.0.try_wait().unwrap().is_none(), "the client ended");

    // The real server's offer (to the first or a repeated discover).
    server.answer(dhcp::OFFER, (xid, mac), [10, 0, 0, 5], 12);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(Instant::now() < deadline, "no request");
        match server.next(10).expect("a message") {
            (dhcp::DISCOVER, x, m, _) => server.answer(dhcp::OFFER, (x, m), [10, 0, 0, 5], 12),
            (dhcp::REQUEST, x, m, _) => {
                server.answer(dhcp::ACK, (x, m), [10, 0, 0, 5], 12);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    let leased: [(IpAddr, u8); 1] = [("10.0.0.5".parse().unwrap(), 24)];
    eventually("the lease is set", || v4(&mut net, "eth0") == leased);
    let gateway = Some(IpAddr::V4(own));
    eventually("the default route is set", || {
        let routes = net.routes().unwrap();
        routes
            .iter()
            .any(|r| r.destination.is_none() && r.gateway == gateway)
    });
    eventually("the DNS server is written", || {
        std::fs::read_to_string("/run/ruix/net/resolv.conf")
            .is_ok_and(|t| t == "nameserver 192.0.2.53\n")
    });

    // Renewal at half the lease, from the leased address, then again.
    for _ in 0..2 {
        let (kind, x, m, ciaddr) = server.next(12).expect("a renewal");
        assert_eq!((kind, ciaddr), (dhcp::REQUEST, [10, 0, 0, 5].into()));
        server.answer(dhcp::ACK, (x, m), [10, 0, 0, 5], 12);
        assert_eq!(v4(&mut net, "eth0"), leased);
    }

    // A restart keeps the address and asks for it again; refused, it is
    // given up at once.
    unsafe { libc::kill(client.0.id() as i32, libc::SIGTERM) };
    assert!(client.0.wait().unwrap().success());
    assert_eq!(v4(&mut net, "eth0"), leased);
    let mut client = start();
    let (kind, x, m, ciaddr) = server.next(10).expect("a confirmation request");
    assert_eq!((kind, ciaddr), (dhcp::REQUEST, Ipv4Addr::UNSPECIFIED));
    assert_eq!(v4(&mut net, "eth0"), leased);
    server.answer(dhcp::NAK, (x, m), [0, 0, 0, 0], 0);
    assert_eq!(server.next(10).expect("a discover").0, dhcp::DISCOVER);
    assert!(v4(&mut net, "eth0").is_empty());
    assert!(client.0.try_wait().unwrap().is_none());
}

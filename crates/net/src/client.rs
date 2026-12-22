//! `ruix-net dhcp <interface>`: takes a DHCP lease and keeps it.
//!
//! Messages are exchanged on a packet socket, which works before the
//! interface has an address; a kernel filter passes only UDP to port 68.
//! Once its sockets are open the process keeps only CAP_NET_ADMIN. The
//! address is given to the kernel with the lease's lifetime, so it goes
//! away by itself should the client die and not come back.

use crate::dhcp::{self, Lease, Message, Reply};
use crate::netlink::{Netlink, PROTO_DHCP, Route};
use std::io;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Options {
    pub interface: String,
    /// Where the lease's DNS servers are written, if they are used.
    pub resolv_conf: Option<PathBuf>,
    /// Where the lease's address is remembered, for a restart.
    pub state: Option<PathBuf>,
}

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

const RESENT: [u64; 6] = [2, 4, 8, 16, 32, 64];
const TP_STATUS_CSUMNOTREADY: u32 = 8;
const PACKET_AUXDATA: libc::c_int = 8;

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn set_option<T>(fd: &OwnedFd, level: i32, name: i32, value: &T) -> io::Result<()> {
    check(unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            level,
            name,
            std::ptr::from_ref(value).cast(),
            size_of::<T>() as libc::socklen_t,
        )
    })
    .map(drop)
}

struct Sockets {
    packet: OwnedFd,
    udp: OwnedFd,
    index: u32,
}

impl Sockets {
    fn open(interface: &str, index: u32) -> io::Result<Self> {
        let protocol = (libc::ETH_P_IP as u16).to_be();
        let new = |domain, kind, protocol| -> io::Result<OwnedFd> {
            let fd = check(unsafe { libc::socket(domain, kind | libc::SOCK_CLOEXEC, protocol) })?;
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        };
        // No protocol yet: nothing is received before the filter is there.
        let packet = new(libc::AF_PACKET, libc::SOCK_DGRAM, 0)?;
        let op = |code: u32, jt, jf, k| libc::sock_filter {
            code: code as u16,
            jt,
            jf,
            k,
        };
        let (load, jump) = (libc::BPF_LD | libc::BPF_ABS, libc::BPF_JMP | libc::BPF_K);
        let mut code = [
            op(load | libc::BPF_B, 0, 0, 9), // the protocol
            op(jump | libc::BPF_JEQ, 0, 6, libc::IPPROTO_UDP as u32),
            op(load | libc::BPF_H, 0, 0, 6), // the fragment's offset
            op(jump | libc::BPF_JSET, 4, 0, 0x1fff),
            op(libc::BPF_LDX | libc::BPF_B | libc::BPF_MSH, 0, 0, 0), // the header's length
            op(libc::BPF_LD | libc::BPF_H | libc::BPF_IND, 0, 0, 2),  // the destination port
            op(jump | libc::BPF_JEQ, 0, 1, dhcp::CLIENT_PORT.into()),
            op(libc::BPF_RET, 0, 0, 0xffff),
            op(libc::BPF_RET, 0, 0, 0),
        ];
        let program = libc::sock_fprog {
            len: code.len() as u16,
            filter: code.as_mut_ptr(),
        };
        set_option(&packet, libc::SOL_SOCKET, libc::SO_ATTACH_FILTER, &program)?;
        set_option(&packet, libc::SOL_PACKET, PACKET_AUXDATA, &1i32)?;
        let mut address: libc::sockaddr_ll = unsafe { zeroed() };
        address.sll_family = libc::AF_PACKET as u16;
        address.sll_protocol = protocol;
        address.sll_ifindex = index as i32;
        check(unsafe {
            libc::bind(
                packet.as_raw_fd(),
                std::ptr::from_ref(&address).cast(),
                size_of::<libc::sockaddr_ll>() as libc::socklen_t,
            )
        })?;
        // Renewals go to the server alone, by the kernel's routes. Replies
        // are read from the packet socket; this one only keeps the kernel
        // from answering them with "port unreachable".
        let udp = new(libc::AF_INET, libc::SOCK_DGRAM, 0)?;
        set_option(&udp, libc::SOL_SOCKET, libc::SO_REUSEADDR, &1i32)?;
        set_option(&udp, libc::SOL_SOCKET, libc::SO_RCVBUF, &0i32)?;
        let mut name = [0u8; libc::IFNAMSIZ];
        name[..interface.len()].copy_from_slice(interface.as_bytes());
        set_option(&udp, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &name)?;
        let local = inet(Ipv4Addr::UNSPECIFIED, dhcp::CLIENT_PORT);
        check(unsafe {
            libc::bind(
                udp.as_raw_fd(),
                std::ptr::from_ref(&local).cast(),
                size_of::<libc::sockaddr_in>() as libc::socklen_t,
            )
        })?;
        Ok(Self { packet, udp, index })
    }

    fn broadcast(&self, message: &Message) -> io::Result<()> {
        let packet = dhcp::frame(
            (message.ciaddr, dhcp::CLIENT_PORT),
            (Ipv4Addr::BROADCAST, dhcp::SERVER_PORT),
            &message.encode(),
        );
        let mut to: libc::sockaddr_ll = unsafe { zeroed() };
        to.sll_family = libc::AF_PACKET as u16;
        to.sll_protocol = (libc::ETH_P_IP as u16).to_be();
        to.sll_ifindex = self.index as i32;
        to.sll_halen = 6;
        to.sll_addr[..6].fill(0xff);
        self.send(&self.packet, &packet, &to)
    }

    fn unicast(&self, message: &Message, server: Ipv4Addr) -> io::Result<()> {
        self.send(
            &self.udp,
            &message.encode(),
            &inet(server, dhcp::SERVER_PORT),
        )
    }

    fn send<T>(&self, fd: &OwnedFd, data: &[u8], to: &T) -> io::Result<()> {
        let n = unsafe {
            libc::sendto(
                fd.as_raw_fd(),
                data.as_ptr().cast(),
                data.len(),
                0,
                std::ptr::from_ref(to).cast(),
                size_of::<T>() as libc::socklen_t,
            )
        };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// The next reply within `wait`, if any; `None` also for a signal or a
    /// packet that is not one.
    fn receive(&self, wait: Duration) -> io::Result<Option<Reply>> {
        let mut poll = libc::pollfd {
            fd: self.packet.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let wait = wait.as_millis().min(60_000) as i32;
        if unsafe { libc::poll(&mut poll, 1, wait) } <= 0 {
            return Ok(None);
        }
        let mut data = [0u8; 2048];
        // Room for one auxiliary message, aligned as its header needs.
        let mut control = [0u64; 16];
        let mut part = libc::iovec {
            iov_base: data.as_mut_ptr().cast(),
            iov_len: data.len(),
        };
        let mut message: libc::msghdr = unsafe { zeroed() };
        message.msg_iov = &mut part;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = size_of::<[u64; 16]>() as _;
        let n = unsafe {
            libc::recvmsg(
                self.packet.as_raw_fd(),
                &mut message,
                libc::MSG_DONTWAIT | libc::MSG_TRUNC,
            )
        };
        if n < 0 {
            let e = io::Error::last_os_error();
            return match e.raw_os_error() {
                // The link went down; the caller watches it.
                Some(libc::EINTR | libc::EAGAIN | libc::ENETDOWN) => Ok(None),
                _ => Err(e),
            };
        }
        let mut verified = true;
        let header = unsafe { libc::CMSG_FIRSTHDR(&message) };
        if !header.is_null() {
            let h = unsafe { &*header };
            if h.cmsg_level == libc::SOL_PACKET && h.cmsg_type == PACKET_AUXDATA {
                // tpacket_auxdata begins with the status.
                let status = unsafe { libc::CMSG_DATA(header).cast::<u32>().read_unaligned() };
                verified = status & TP_STATUS_CSUMNOTREADY == 0;
            }
        }
        let packet = data.get(..n as usize).unwrap_or(&[]);
        Ok(dhcp::parse_frame(packet, verified).and_then(|(_, m)| Reply::parse(m)))
    }
}

fn inet(ip: Ipv4Addr, port: u16) -> libc::sockaddr_in {
    let mut a: libc::sockaddr_in = unsafe { zeroed() };
    a.sin_family = libc::AF_INET as u16;
    a.sin_port = port.to_be();
    a.sin_addr.s_addr = u32::from(ip).to_be();
    a
}

/// Give up every capability but CAP_NET_ADMIN.
fn drop_capabilities() -> io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    const NET_ADMIN: u32 = 1 << 12;
    let header = Header {
        version: 0x2008_0522,
        pid: 0,
    };
    let none = Data {
        effective: 0,
        permitted: 0,
        inheritable: 0,
    };
    let data = [
        Data {
            effective: NET_ADMIN,
            permitted: NET_ADMIN,
            ..none
        },
        none,
    ];
    unsafe {
        libc::prctl(
            libc::PR_CAP_AMBIENT,
            libc::PR_CAP_AMBIENT_CLEAR_ALL,
            0,
            0,
            0,
        );
        if libc::syscall(libc::SYS_capset, &header, data.as_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn random() -> u32 {
    let mut b = [0u8; 4];
    let n = unsafe { libc::getrandom(b.as_mut_ptr().cast(), 4, 0) };
    if n == 4 {
        u32::from_ne_bytes(b)
    } else {
        std::process::id()
    }
}

struct Client {
    options: Options,
    net: Netlink,
    sockets: Sockets,
    index: u32,
    mac: [u8; 6],
    carrier: bool,
}

/// What servers say of an address had before.
enum Confirmed {
    Lease(Lease),
    Refused,
    NoAnswer,
}

/// Why waiting ended without an answer.
enum Waited {
    Stopped,
    /// The cable (or access point) came back: perhaps another network.
    LinkCameUp,
    TimedOut,
}

pub fn run(options: Options) -> Result<(), String> {
    let name = crate::config::check_name(&options.interface)?;
    unsafe {
        let mut action: libc::sigaction = zeroed();
        action.sa_sigaction = stop as extern "C" fn(libc::c_int) as usize;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
    let at = |e: io::Error| format!("{name}: {e}");
    let mut net = Netlink::open().map_err(|e| format!("netlink: {e}"))?;
    let link = net.link(&name).map_err(at)?;
    let mac = link
        .mac
        .as_slice()
        .try_into()
        .map_err(|_| format!("{name}: not an Ethernet interface"))?;
    net.set_up(link.index, true).map_err(at)?;
    let sockets = Sockets::open(&name, link.index).map_err(at)?;
    drop_capabilities().map_err(|e| format!("drop capabilities: {e}"))?;
    let mut client = Client {
        options,
        net,
        sockets,
        index: link.index,
        mac,
        carrier: false,
    };
    client.carrier = client.has_carrier();
    client.serve().map_err(at)
}

impl Client {
    fn log(&self, text: &str) {
        eprintln!("ruix-net: {}: {text}", self.options.interface);
    }

    fn has_carrier(&self) -> bool {
        // Unreadable while the interface is down.
        std::fs::read_to_string(format!("/sys/class/net/{}/carrier", self.options.interface))
            .is_ok_and(|t| t.trim() == "1")
    }

    /// Wait until `until` for a reply `wanted` accepts.
    fn wait(
        &mut self,
        until: Instant,
        xid: u32,
        wanted: &dyn Fn(&Reply) -> bool,
    ) -> io::Result<Result<Reply, Waited>> {
        loop {
            if STOP.load(Ordering::SeqCst) {
                return Ok(Err(Waited::Stopped));
            }
            let had = self.carrier;
            self.carrier = self.has_carrier();
            if self.carrier && !had {
                return Ok(Err(Waited::LinkCameUp));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Err(Waited::TimedOut));
            }
            // Look at the carrier (and for a stop) every two seconds.
            let step = left.min(Duration::from_secs(2));
            if let Some(reply) = self.sockets.receive(step)?
                && reply.xid == xid
                && reply.mac == self.mac
                && wanted(&reply)
            {
                return Ok(Ok(reply));
            }
        }
    }

    fn message(&self, kind: u8, xid: u32, started: Instant) -> Message {
        Message {
            kind,
            xid,
            mac: self.mac,
            seconds: started.elapsed().as_secs().min(0xffff) as u16,
            ciaddr: Ipv4Addr::UNSPECIFIED,
            requested: None,
            server: None,
        }
    }

    fn send(&self, message: &Message) {
        if let Err(e) = self.sockets.broadcast(message) {
            self.log(&format!("send: {e}"));
        }
    }

    /// The address a lease before this start had, if it is still set.
    fn remembered(&mut self) -> Option<Ipv4Addr> {
        let text = std::fs::read_to_string(self.options.state.as_ref()?).ok()?;
        let ip: Ipv4Addr = text.trim().parse().ok()?;
        let set = self.net.addresses().ok()?;
        set.iter()
            .any(|a| a.index == self.index && a.address == IpAddr::V4(ip))
            .then_some(ip)
    }

    fn serve(&mut self) -> io::Result<()> {
        let mut before = self.remembered();
        if before.is_none() {
            self.net.flush(self.index, true)?;
        }
        loop {
            // Ask for the address had before, then for any.
            let got = match before.take() {
                Some(ip) => match self.confirm(ip)? {
                    Confirmed::Lease(lease) => Some(lease),
                    Confirmed::Refused => {
                        self.unset()?;
                        self.acquire()?
                    }
                    // It stays until its lease ends or another replaces it.
                    Confirmed::NoAnswer => self.acquire()?,
                },
                None => self.acquire()?,
            };
            let Some(lease) = got else {
                return Ok(()); // stopped
            };
            if self.keep(lease)? {
                return Ok(());
            }
        }
    }

    /// INIT-REBOOT: ask whether an address from before is still ours.
    fn confirm(&mut self, ip: Ipv4Addr) -> io::Result<Confirmed> {
        let xid = random();
        let started = Instant::now();
        for seconds in &RESENT[..2] {
            let mut m = self.message(dhcp::REQUEST, xid, started);
            m.requested = Some(ip);
            self.send(&m);
            let until = Instant::now() + Duration::from_secs(*seconds);
            let answer = self.wait(until, xid, &|r| matches!(r.kind, dhcp::ACK | dhcp::NAK))?;
            match answer {
                Ok(r) if r.kind == dhcp::NAK => return Ok(Confirmed::Refused),
                Ok(r) => {
                    if let Some(lease) = self.accept(&r) {
                        return Ok(Confirmed::Lease(lease));
                    }
                }
                Err(Waited::Stopped) => break,
                Err(_) => {}
            }
        }
        Ok(Confirmed::NoAnswer)
    }

    fn accept(&self, reply: &Reply) -> Option<Lease> {
        match reply.lease() {
            Ok(lease) => Some(lease),
            Err(e) => {
                self.log(&format!("ignored a server's answer: {e}"));
                None
            }
        }
    }

    /// Discover servers until one gives a lease; `None` when stopped.
    fn acquire(&mut self) -> io::Result<Option<Lease>> {
        let started = Instant::now();
        let mut tries = 0;
        loop {
            let xid = random();
            let wait = RESENT[tries.min(RESENT.len() - 1)];
            // Up to a second more, so machines started together spread out.
            let until = Instant::now()
                + Duration::from_secs(wait)
                + Duration::from_millis(u64::from(random() % 1000));
            tries += 1;
            let discover = self.message(dhcp::DISCOVER, xid, started);
            self.send(&discover);
            let offer = loop {
                match self.wait(until, xid, &|r| r.kind == dhcp::OFFER)? {
                    Ok(r) => {
                        if let Some(lease) = self.accept(&r) {
                            break Some(lease);
                        }
                    }
                    Err(Waited::Stopped) => return Ok(None),
                    Err(Waited::LinkCameUp) => {
                        tries = 0;
                        break None;
                    }
                    Err(Waited::TimedOut) => break None,
                }
            };
            if tries == 3 && offer.is_none() {
                self.log("no DHCP server has answered yet; still asking");
            }
            let Some(offer) = offer else { continue };
            for seconds in &RESENT[..3] {
                let mut m = self.message(dhcp::REQUEST, xid, started);
                m.requested = Some(offer.ip);
                m.server = Some(offer.server);
                self.send(&m);
                let until = Instant::now() + Duration::from_secs(*seconds);
                let server = offer.server;
                match self.wait(until, xid, &|r| {
                    matches!(r.kind, dhcp::ACK | dhcp::NAK) && r.server == Some(server)
                })? {
                    Ok(r) if r.kind == dhcp::ACK => {
                        if let Some(lease) = self.accept(&r) {
                            return Ok(Some(lease));
                        }
                        break;
                    }
                    Ok(_) => {
                        self.log(&format!("{server} refused {}", offer.ip));
                        break;
                    }
                    Err(Waited::Stopped) => return Ok(None),
                    Err(_) => {}
                }
            }
        }
    }

    /// Set the lease's address and routes and renew it for as long as the
    /// servers allow. Whether the client was stopped (the address stays).
    fn keep(&mut self, mut lease: Lease) -> io::Result<bool> {
        let mut since = Instant::now();
        self.apply(&lease)?;
        self.log(&format!(
            "leased {}/{} from {} for {} seconds",
            lease.ip, lease.prefix, lease.server, lease.seconds
        ));
        loop {
            let at = |seconds: u32| since + Duration::from_secs(seconds.into());
            let (renew, rebind, end) = (at(lease.t1), at(lease.t2), at(lease.seconds));
            match self.wait(renew, 0, &|_| false)? {
                Err(Waited::Stopped) => return Ok(true),
                Err(Waited::LinkCameUp) => match self.confirm(lease.ip)? {
                    Confirmed::Lease(new) => {
                        lease = new;
                        since = Instant::now();
                        self.apply(&lease)?;
                        continue;
                    }
                    Confirmed::Refused => {
                        self.log(&format!("lost the lease of {}", lease.ip));
                        self.unset()?;
                        return Ok(false);
                    }
                    // The lease is still valid: keep it.
                    Confirmed::NoAnswer => continue,
                },
                _ => {}
            }
            // Renewing: the lease's server, then (rebinding) any.
            let xid = random();
            let started = Instant::now();
            let answer = loop {
                let now = Instant::now();
                if now >= end {
                    break None;
                }
                let mut m = self.message(dhcp::REQUEST, xid, started);
                m.ciaddr = lease.ip;
                let phase = if now < rebind {
                    if let Err(e) = self.sockets.unicast(&m, lease.server) {
                        self.log(&format!("renew: {e}"));
                    }
                    rebind
                } else {
                    self.send(&m);
                    end
                };
                // Half of what is left of the phase, at least a minute
                // (RFC 2131), or less when the lease is short.
                let left = phase - now;
                let pause = (left / 2).max(left.min(Duration::from_secs(60)));
                let until = now + pause.max(Duration::from_secs(1)).min(end - now);
                match self.wait(until, xid, &|r| matches!(r.kind, dhcp::ACK | dhcp::NAK))? {
                    Ok(r) => break Some(r),
                    Err(Waited::Stopped) => return Ok(true),
                    // Asked again at once if the link came back.
                    Err(_) => {}
                }
            };
            let renewed = answer
                .filter(|r| r.kind == dhcp::ACK)
                .and_then(|r| self.accept(&r));
            match renewed {
                Some(new) => {
                    if new.ip != lease.ip {
                        self.unset()?;
                    }
                    lease = new;
                    since = Instant::now();
                    self.apply(&lease)?;
                    self.log(&format!(
                        "renewed {} for {} seconds",
                        lease.ip, lease.seconds
                    ));
                }
                None => {
                    self.log(&format!("lost the lease of {}", lease.ip));
                    self.unset()?;
                    return Ok(false);
                }
            }
        }
    }

    fn apply(&mut self, lease: &Lease) -> io::Result<()> {
        let ip = IpAddr::V4(lease.ip);
        for a in self.net.addresses()? {
            let other = a.address != ip || a.prefix != lease.prefix;
            if a.index == self.index && a.address.is_ipv4() && other {
                self.net.delete_address(&a)?;
            }
        }
        // An endless lease is 2^32-1 seconds, the kernel's "forever" too.
        self.net
            .add_address(self.index, ip, lease.prefix, Some(lease.seconds))?;
        let wanted: Vec<Route> = lease
            .routes
            .iter()
            .map(|((to, prefix), gateway)| Route {
                destination: (*prefix > 0).then_some((IpAddr::V4(*to), *prefix)),
                gateway: gateway.map(IpAddr::V4),
                index: self.index,
                protocol: PROTO_DHCP,
            })
            // The kernel cannot name a default route with neither.
            .filter(|r| r.destination.is_some() || r.gateway.is_some())
            .collect();
        let old: Vec<Route> = self
            .net
            .routes()?
            .into_iter()
            .filter(|r| r.index == self.index && r.protocol == PROTO_DHCP)
            .filter(|r| r.gateway.is_none_or(|g| g.is_ipv4()))
            .collect();
        for route in old.iter().filter(|r| !wanted.contains(r)) {
            let _ = self.net.delete_route(route);
        }
        for route in wanted.iter().filter(|r| !old.contains(r)) {
            let near = match route.gateway {
                Some(IpAddr::V4(g)) => {
                    let differ = u32::from(g) ^ u32::from(lease.ip);
                    differ.leading_zeros() >= u32::from(lease.prefix)
                }
                _ => true,
            };
            // One bad route does not cost the others.
            if let Err(e) = self.net.add_route(route, false, !near) {
                self.log(&format!("route {:?}: {e}", route.destination));
            }
        }
        if let Some(path) = &self.options.resolv_conf {
            let servers: Vec<IpAddr> = lease.dns.iter().copied().map(IpAddr::V4).collect();
            crate::setup::write_resolv_conf(path, &servers)?;
        }
        if let Some(path) = &self.options.state {
            std::fs::write(path, format!("{}\n", lease.ip))?;
        }
        Ok(())
    }

    fn unset(&mut self) -> io::Result<()> {
        self.net.flush(self.index, true)
    }
}

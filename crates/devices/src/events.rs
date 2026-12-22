//! The kernel's messages about devices (uevents).

use std::io;
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// A device that was added.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub modalias: Option<String>,
    /// Its file, below /dev.
    pub file: Option<String>,
}

/// Read a message: `add@/devices/...`, then `KEY=value` texts, each ended
/// by a zero byte. `None` for anything but an added device.
pub fn parse(message: &[u8]) -> Option<Added> {
    let mut added = Added::default();
    let mut action = false;
    for text in message.split(|b| *b == 0) {
        let Some((key, value)) = std::str::from_utf8(text).ok()?.split_once('=') else {
            continue;
        };
        match key {
            "ACTION" => action = value == "add",
            "MODALIAS" if !value.is_empty() => added.modalias = Some(value.to_owned()),
            "DEVNAME" => {
                // Newer kernels give a path below /dev, some a whole one.
                let name = value.strip_prefix("/dev/").unwrap_or(value);
                let sound = name.split('/').all(|part| !matches!(part, "" | "." | ".."));
                if sound {
                    added.file = Some(name.to_owned());
                }
            }
            _ => {}
        }
    }
    action.then_some(added)
}

pub enum Event {
    Added(Added),
    /// Messages were lost: look at every device again.
    Lost,
}

pub struct Events(OwnedFd);

impl Events {
    pub fn open() -> io::Result<Events> {
        unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
                libc::NETLINK_KOBJECT_UEVENT,
            );
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            // Many devices may appear while one module loads.
            let size: libc::c_int = 4 << 20;
            libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                std::ptr::from_ref(&size).cast(),
                size_of::<libc::c_int>() as u32,
            );
            let mut address: libc::sockaddr_nl = zeroed();
            address.nl_family = libc::AF_NETLINK as u16;
            address.nl_groups = 1; // the kernel's own messages
            let length = size_of::<libc::sockaddr_nl>() as u32;
            if libc::bind(fd.as_raw_fd(), std::ptr::from_ref(&address).cast(), length) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Events(fd))
        }
    }

    pub fn next(&self) -> io::Result<Event> {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut from: libc::sockaddr_nl = unsafe { zeroed() };
            let mut length = size_of::<libc::sockaddr_nl>() as u32;
            let n = unsafe {
                libc::recvfrom(
                    self.0.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    0,
                    std::ptr::from_mut(&mut from).cast(),
                    &mut length,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::ENOBUFS) => return Ok(Event::Lost),
                    _ => return Err(e),
                }
            }
            // Only the kernel is believed (port 0), not another process.
            if from.nl_pid != 0 {
                continue;
            }
            if let Some(added) = parse(&buffer[..n as usize]) {
                return Ok(Event::Added(added));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_devices_are_read_and_others_ignored() {
        let message =
            b"add@/devices/x\0ACTION=add\0DEVPATH=/devices/x\0MODALIAS=usb:v1\0DEVNAME=snd/pcmC0D0p\0";
        assert_eq!(
            parse(message),
            Some(Added {
                modalias: Some("usb:v1".into()),
                file: Some("snd/pcmC0D0p".into()),
            })
        );
        assert_eq!(parse(b"remove@/x\0ACTION=remove\0DEVNAME=sda\0"), None);
        let outside = parse(b"add@/x\0ACTION=add\0DEVNAME=../etc/passwd\0").unwrap();
        assert_eq!(outside.file, None);
        assert_eq!(parse(b"\xff\xfe"), None);
        assert_eq!(parse(b""), None);
    }
}

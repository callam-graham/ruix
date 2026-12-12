//! A service's account and sandbox, applied in the child between `fork`
//! and `execve`.
//!
//! An isolated service gets a private mount namespace in which the whole
//! file system is read-only except its `writable` paths, a fresh `/tmp`
//! (and `/dev/shm`), an empty capability bounding set apart from the
//! capabilities it keeps, and `no_new_privs`, so set-user-ID programs
//! cannot give it more. Device nodes stay usable: a read-only mount does
//! not stop writes to devices.
//!
//! As root (PID 1) the child then switches to the service's account. Run
//! by another account (tests), the sandbox is built inside a new user
//! namespace mapping only that account, and the account is not changed.

use ruix_common::{CAPABILITIES, ServiceSpec, SystemManifest};
use std::ffi::CString;
use std::io;
use std::path::Path;

/// The account a service runs as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub uid: u32,
    pub gid: u32,
    /// Supplementary group IDs.
    pub groups: Vec<u32>,
}

impl Credentials {
    pub fn root() -> Self {
        Self {
            uid: 0,
            gid: 0,
            groups: Vec::new(),
        }
    }

    /// The account of `spec` in `manifest` (validated): its user's uid,
    /// its group's gid and the user's supplementary groups.
    pub fn of(manifest: &SystemManifest, spec: &ServiceSpec) -> Result<Self, String> {
        let uid = manifest
            .account_uid(&spec.user)
            .ok_or_else(|| format!("unknown account {}", spec.user))?;
        let gid = manifest
            .group_gid(&spec.group)
            .ok_or_else(|| format!("unknown group {}", spec.group))?;
        let mut groups: Vec<u32> = manifest
            .accounts
            .get(&spec.user)
            .map(|a| {
                a.supplementary_groups
                    .iter()
                    .filter_map(|g| manifest.group_gid(g))
                    .collect()
            })
            .unwrap_or_default();
        groups.sort();
        groups.dedup();
        Ok(Self { uid, gid, groups })
    }
}

/// Everything the child needs, prepared before `fork` (the child only
/// makes system calls).
pub struct Prepared {
    isolated: bool,
    /// A container (Phase 22), instead of the plain sandbox.
    container: Option<crate::container::Plan>,
    credentials: Credentials,
    writable: Vec<CString>,
    capabilities: u64,
    last_capability: u32,
    working_directory: Option<CString>,
    /// Running as root: switch accounts. Otherwise build the sandbox in a
    /// user namespace.
    as_root: bool,
    outer_uid: u32,
    uid_map: CString,
    gid_map: CString,
}

fn cstring(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))
}

/// The highest capability number the kernel knows.
fn last_capability() -> u32 {
    std::fs::read_to_string("/proc/sys/kernel/cap_last_cap")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(CAPABILITIES.len() as u32 - 1)
}

impl Prepared {
    /// Prepare service `id`'s sandbox. A container joins `cgroup` (its
    /// cgroup directory) if given.
    pub fn new(
        id: &str,
        spec: &ServiceSpec,
        credentials: &Credentials,
        cgroup: Option<&Path>,
    ) -> io::Result<Self> {
        let mut capabilities = 0u64;
        for name in &spec.capabilities {
            let number = CAPABILITIES
                .iter()
                .position(|c| c == name)
                .ok_or_else(|| io::Error::other(format!("unknown capability {name}")))?;
            capabilities |= 1 << number;
        }
        let (outer_uid, outer_gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let container = spec
            .container
            .as_ref()
            .map(|c| crate::container::Plan::new(id, spec, c, credentials, cgroup))
            .transpose()?;
        Ok(Self {
            isolated: spec.isolated,
            container,
            credentials: credentials.clone(),
            writable: spec
                .writable
                .iter()
                .map(|p| cstring(p))
                .collect::<io::Result<_>>()?,
            capabilities,
            last_capability: last_capability(),
            working_directory: spec.working_directory.as_deref().map(cstring).transpose()?,
            as_root: outer_uid == 0,
            outer_uid,
            uid_map: cstring(&format!("{outer_uid} {outer_uid} 1\n"))?,
            gid_map: cstring(&format!("{outer_gid} {outer_gid} 1\n"))?,
        })
    }

    /// Whether running the service needs anything done in the child.
    pub fn needed(&self) -> bool {
        self.isolated
            || self.working_directory.is_some()
            || (self.as_root && self.credentials != Credentials::root())
    }

    /// Apply the sandbox and account. Runs in the forked child: system
    /// calls only, no allocation.
    ///
    /// # Safety
    /// Only between `fork` and `execve`.
    pub unsafe fn enter(&self) -> io::Result<()> {
        unsafe {
            if let Some(plan) = &self.container {
                let userns =
                    (!self.as_root).then_some((self.uid_map.as_c_str(), self.gid_map.as_c_str()));
                plan.unshare(userns)?;
                // Returns in the service, inside the container.
                plan.enter()?;
            } else if self.isolated {
                if !self.as_root {
                    check(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS))?;
                    write_file(c"/proc/self/setgroups", b"deny")?;
                    write_file(c"/proc/self/uid_map", self.uid_map.as_bytes())?;
                    write_file(c"/proc/self/gid_map", self.gid_map.as_bytes())?;
                } else {
                    check(libc::unshare(libc::CLONE_NEWNS))?;
                }
                self.mounts()?;
            }
            if self.isolated {
                for cap in 0..=self.last_capability {
                    if self.capabilities & (1 << cap) == 0
                        && libc::prctl(libc::PR_CAPBSET_DROP, cap as libc::c_ulong, 0, 0, 0) != 0
                    {
                        let error = io::Error::last_os_error();
                        // Capabilities this kernel does not have.
                        if error.raw_os_error() != Some(libc::EINVAL) {
                            return Err(error);
                        }
                    }
                }
            }
            let Credentials { uid, gid, groups } = &self.credentials;
            let switch = self.as_root && (*uid != 0 || *gid != 0 || !groups.is_empty());
            if switch {
                check(libc::setgroups(groups.len(), groups.as_ptr()))?;
                check(libc::setgid(*gid))?;
                if self.capabilities != 0 && *uid != 0 {
                    check(libc::prctl(libc::PR_SET_KEEPCAPS, 1, 0, 0, 0))?;
                }
                check(libc::setuid(*uid))?;
            }
            if self.isolated {
                // Exactly the kept capabilities: permitted, effective and
                // inheritable, and ambient so they survive `execve` for a
                // service that is not root.
                set_capabilities(self.capabilities)?;
                if self.as_root && *uid != 0 || !self.as_root && self.outer_uid != 0 {
                    for cap in 0..=self.last_capability {
                        if self.capabilities & (1 << cap) != 0 {
                            check(libc::prctl(
                                libc::PR_CAP_AMBIENT,
                                libc::PR_CAP_AMBIENT_RAISE as libc::c_ulong,
                                cap as libc::c_ulong,
                                0,
                                0,
                            ))?;
                        }
                    }
                }
                check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
                if let Some(plan) = &self.container {
                    plan.filter()?;
                }
            }
            if let Some(dir) = &self.working_directory {
                check(libc::chdir(dir.as_ptr()))?;
            }
            Ok(())
        }
    }

    unsafe fn mounts(&self) -> io::Result<()> {
        unsafe {
            let none = std::ptr::null::<libc::c_char>();
            check(libc::mount(
                none,
                c"/".as_ptr(),
                none,
                libc::MS_REC | libc::MS_PRIVATE,
                std::ptr::null(),
            ))?;
            // The writable paths become mounts of their own, so they can
            // stay writable below a read-only root.
            for path in &self.writable {
                check(libc::mount(
                    path.as_ptr(),
                    path.as_ptr(),
                    none,
                    libc::MS_BIND | libc::MS_REC,
                    std::ptr::null(),
                ))?;
            }
            mount_setattr(c"/", MOUNT_ATTR_RDONLY, 0)?;
            for path in &self.writable {
                mount_setattr(path, 0, MOUNT_ATTR_RDONLY)?;
            }
            check(libc::mount(
                c"tmpfs".as_ptr(),
                c"/tmp".as_ptr(),
                c"tmpfs".as_ptr(),
                libc::MS_NOSUID | libc::MS_NODEV,
                c"mode=1777".as_ptr().cast(),
            ))?;
            let mut st: libc::stat = std::mem::zeroed();
            if libc::stat(c"/dev/shm".as_ptr(), &mut st) == 0 {
                check(libc::mount(
                    c"tmpfs".as_ptr(),
                    c"/dev/shm".as_ptr(),
                    c"tmpfs".as_ptr(),
                    libc::MS_NOSUID | libc::MS_NODEV,
                    c"mode=1777".as_ptr().cast(),
                ))?;
            }
            Ok(())
        }
    }
}

const MOUNT_ATTR_RDONLY: u64 = 0x1;

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// Set or clear mount attributes on `path` and every mount below it.
pub(crate) unsafe fn mount_setattr(path: &std::ffi::CStr, set: u64, clear: u64) -> io::Result<()> {
    let attr = MountAttr {
        attr_set: set,
        attr_clr: clear,
        propagation: 0,
        userns_fd: 0,
    };
    let rc = unsafe {
        libc::syscall(
            libc::SYS_mount_setattr,
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_RECURSIVE as libc::c_uint,
            &attr as *const MountAttr,
            std::mem::size_of::<MountAttr>(),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[repr(C)]
struct CapHeader {
    version: u32,
    pid: libc::c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

const CAPABILITY_VERSION_3: u32 = 0x2008_0522;

unsafe fn set_capabilities(mask: u64) -> io::Result<()> {
    let header = CapHeader {
        version: CAPABILITY_VERSION_3,
        pid: 0,
    };
    let low = mask as u32;
    let high = (mask >> 32) as u32;
    let data = [
        CapData {
            effective: low,
            permitted: low,
            inheritable: low,
        },
        CapData {
            effective: high,
            permitted: high,
            inheritable: high,
        },
    ];
    check(unsafe { libc::syscall(libc::SYS_capset, &header, data.as_ptr()) } as libc::c_int)
}

pub(crate) unsafe fn write_file(path: &std::ffi::CStr, bytes: &[u8]) -> io::Result<()> {
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let written = libc::write(fd, bytes.as_ptr().cast(), bytes.len());
        libc::close(fd);
        if written != bytes.len() as isize {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

pub(crate) fn check(rc: libc::c_int) -> io::Result<()> {
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The first required secret of `spec` missing under `root`.
pub fn missing_secret<'a>(root: &Path, spec: &'a ServiceSpec) -> Option<&'a str> {
    spec.secrets
        .iter()
        .find(|path| std::fs::symlink_metadata(root.join(path.trim_start_matches('/'))).is_err())
        .map(String::as_str)
}

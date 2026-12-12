//! Service containers (Phase 22): the isolated sandbox of `sandbox.rs`,
//! strengthened towards what `guix shell --container` gives.
//!
//! A container has its own mount, PID, IPC, UTS and cgroup namespaces, and
//! its own network namespace (only a loopback interface) unless it uses the
//! machine's network. Its root file system is a fresh tmpfs holding only
//! its store closure, its declared readable, writable and secret paths, a
//! minimal `/dev`, a new `/proc`, a private `/tmp` and generated
//! `/etc/passwd`, `/etc/group` and `/etc/hosts`; everything but the
//! writable paths and `/tmp` is read-only. It runs in its own cgroup with
//! its declared limits, and under a seccomp filter refusing the system
//! calls of [`REFUSED_SYSTEM_CALLS`] it has not declared.
//!
//! Three processes: the process steelman started waits in the machine's
//! PID namespace (so steelman supervises it like any service, and its exit
//! status is the service's); its child is PID 1 of the container, which
//! builds the root file system, starts the service as PID 2 and reaps
//! orphans; when it exits, the kernel kills everything left in the
//! container. The service is not PID 1 because PID 1 only receives the
//! signals it handles, and a service's SIGTERM must work as it does
//! outside.
//!
//! Everything is prepared before `fork`: the child only makes system calls.

use ruix_common::{ContainerNetwork, ContainerSpec, REFUSED_SYSTEM_CALLS, ServiceSpec};
use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::sandbox::{Credentials, check, mount_setattr, write_file};

const MOUNT_ATTR_RDONLY: u64 = 0x1;
const MOUNT_ATTR_NOSUID: u64 = 0x2;

/// Where the root is assembled: a tmpfs mounted over `/tmp` (in the
/// container's own mount namespace) becomes a temporary root, under which
/// the machine's root is `/oldroot` and the container's `/newroot`.
const STAGING: &CStr = c"/tmp";
const OLD: &str = "/oldroot";
const NEW: &str = "/newroot";

/// The musl dynamic loader's path on a ruix machine (a link into the
/// generation's profile).
const MUSL_LOADER: &str = "/lib/ld-musl-x86_64.so.1";

/// Device nodes bound from the machine.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "tty"];

/// One step of assembling the root, run in order by the container's PID 1.
enum Step {
    Mkdir(CString),
    Touch(CString),
    Bind {
        source: CString,
        target: CString,
    },
    Tmpfs {
        target: CString,
        data: CString,
        flags: libc::c_ulong,
    },
    Proc(CString),
    Write {
        path: CString,
        bytes: Vec<u8>,
    },
    Symlink {
        target: CString,
        path: CString,
    },
}

/// The prepared container of one service.
pub(crate) struct Plan {
    flags: libc::c_int,
    host_name: CString,
    loopback: bool,
    cgroup_procs: Option<CString>,
    steps: Vec<Step>,
    /// Paths that stay writable once the root is read-only.
    writable: Vec<CString>,
    filter: Vec<libc::sock_filter>,
}

fn cstring(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))
}

/// Builds the step list: directories are created once, parents first.
struct Builder {
    steps: Vec<Step>,
    made: std::collections::BTreeSet<String>,
}

impl Builder {
    fn mkdir_all(&mut self, path: &str) -> io::Result<()> {
        let mut at = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            at.push('/');
            at.push_str(part);
            if self.made.insert(at.clone()) {
                self.steps.push(Step::Mkdir(cstring(&at)?));
            }
        }
        Ok(())
    }

    /// Bind the machine's `path` at the same place in the container.
    fn bind(&mut self, path: &str) -> io::Result<()> {
        let source = Path::new(path);
        let metadata = std::fs::metadata(source)
            .map_err(|e| io::Error::new(e.kind(), format!("container path {path}: {e}")))?;
        let target = format!("{NEW}{path}");
        if metadata.is_dir() {
            self.mkdir_all(&target)?;
        } else {
            let parent = Path::new(&target).parent().unwrap_or(Path::new(NEW));
            self.mkdir_all(&parent.to_string_lossy())?;
            self.steps.push(Step::Touch(cstring(&target)?));
        }
        self.steps.push(Step::Bind {
            source: cstring(&format!("{OLD}{path}"))?,
            target: cstring(&target)?,
        });
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: Vec<u8>) -> io::Result<()> {
        self.steps.push(Step::Write {
            path: cstring(&format!("{NEW}{path}"))?,
            bytes,
        });
        Ok(())
    }
}

/// The service's cgroup under `root` (created if missing), with `spec`'s
/// limits written. Limits a kernel cannot apply are an error, not ignored.
pub fn prepare_cgroup(root: &Path, id: &str, spec: &ContainerSpec) -> io::Result<PathBuf> {
    let dir = root.join(id);
    match std::fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => {
            return Err(io::Error::new(
                e.kind(),
                format!("create cgroup {}: {e}", dir.display()),
            ));
        }
    }
    let limits = [
        ("memory.max", spec.memory_max.map(|v| v.to_string())),
        ("pids.max", spec.pids_max.map(|v| v.to_string())),
        ("cpu.weight", spec.cpu_weight.map(|v| v.to_string())),
    ];
    for (file, value) in limits {
        let path = dir.join(file);
        match value {
            Some(value) => std::fs::write(&path, value).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("set {file} for {id} (is the cgroup controller enabled?): {e}"),
                )
            })?,
            // A limit no longer declared is lifted.
            None if path.exists() => {
                let default = if file == "cpu.weight" { "100" } else { "max" };
                std::fs::write(&path, default)?;
            }
            None => {}
        }
    }
    Ok(dir)
}

impl Plan {
    /// Prepare the container of service `id`. `cgroup` is its cgroup
    /// directory, which the container joins (none: it stays in steelman's).
    pub(crate) fn new(
        id: &str,
        spec: &ServiceSpec,
        container: &ContainerSpec,
        credentials: &Credentials,
        cgroup: Option<&Path>,
    ) -> io::Result<Self> {
        let mut b = Builder {
            steps: Vec::new(),
            made: Default::default(),
        };
        b.mkdir_all(NEW)?;
        b.steps.push(Step::Tmpfs {
            target: cstring(NEW)?,
            data: cstring("mode=0755")?,
            flags: libc::MS_NOSUID | libc::MS_NODEV,
        });
        // /dev: a few device nodes, the standard links and a private /dev/shm.
        b.mkdir_all(&format!("{NEW}/dev"))?;
        b.steps.push(Step::Tmpfs {
            target: cstring(&format!("{NEW}/dev"))?,
            data: cstring("mode=0755")?,
            flags: libc::MS_NOSUID | libc::MS_NOEXEC,
        });
        for device in DEVICES {
            if Path::new("/dev").join(device).exists() {
                b.steps
                    .push(Step::Touch(cstring(&format!("{NEW}/dev/{device}"))?));
                b.steps.push(Step::Bind {
                    source: cstring(&format!("{OLD}/dev/{device}"))?,
                    target: cstring(&format!("{NEW}/dev/{device}"))?,
                });
            }
        }
        for (link, target) in [
            ("fd", "/proc/self/fd"),
            ("stdin", "/proc/self/fd/0"),
            ("stdout", "/proc/self/fd/1"),
            ("stderr", "/proc/self/fd/2"),
        ] {
            b.steps.push(Step::Symlink {
                target: cstring(target)?,
                path: cstring(&format!("{NEW}/dev/{link}"))?,
            });
        }
        for (dir, mode) in [("/dev/shm", "mode=1777"), ("/tmp", "mode=1777")] {
            b.mkdir_all(&format!("{NEW}{dir}"))?;
            b.steps.push(Step::Tmpfs {
                target: cstring(&format!("{NEW}{dir}"))?,
                data: cstring(mode)?,
                flags: libc::MS_NOSUID | libc::MS_NODEV,
            });
        }
        b.mkdir_all(&format!("{NEW}/proc"))?;
        b.steps.push(Step::Proc(cstring(&format!("{NEW}/proc"))?));
        // /etc: the accounts the service sees, and its host name.
        b.mkdir_all(&format!("{NEW}/etc"))?;
        let home = spec
            .environment
            .get("HOME")
            .cloned()
            .or_else(|| spec.working_directory.clone())
            .unwrap_or_else(|| "/".into());
        let mut passwd = String::from("root:x:0:0:root:/:/bin/false\n");
        let mut group = String::from("root:x:0:\n");
        if credentials.uid != 0 {
            passwd.push_str(&format!(
                "{}:x:{}:{}::{home}:/bin/false\n",
                spec.user, credentials.uid, credentials.gid
            ));
        }
        if credentials.gid != 0 {
            group.push_str(&format!("{}:x:{}:\n", spec.group, credentials.gid));
        }
        passwd.push_str("nobody:x:65534:65534::/:/bin/false\n");
        group.push_str("nogroup:x:65534:\n");
        b.write("/etc/passwd", passwd.into_bytes())?;
        b.write("/etc/group", group.into_bytes())?;
        b.write(
            "/etc/hosts",
            format!("127.0.0.1 localhost {id}\n::1 localhost\n").into_bytes(),
        )?;
        if container.network == ContainerNetwork::Host {
            // The machine's resolver configuration (a link to the file the
            // networking service writes), when it has one.
            if let Ok(resolv) = std::fs::canonicalize("/etc/resolv.conf") {
                b.steps
                    .push(Step::Touch(cstring(&format!("{NEW}/etc/resolv.conf"))?));
                b.steps.push(Step::Bind {
                    source: cstring(&format!("{OLD}{}", resolv.display()))?,
                    target: cstring(&format!("{NEW}/etc/resolv.conf"))?,
                });
            }
        }
        for path in &container.store_paths {
            b.bind(path)?;
        }
        // The machine's musl loader, for the bootstrap's dynamically linked
        // musl programs (BusyBox, OpenSSH), which name it by its usual path
        // rather than a store path; unless a readable path provides it.
        let covered = container
            .readable
            .iter()
            .any(|p| MUSL_LOADER.starts_with(&format!("{p}/")));
        if !covered && let Ok(loader) = std::fs::canonicalize(MUSL_LOADER) {
            b.mkdir_all(&format!("{NEW}/lib"))?;
            b.steps
                .push(Step::Touch(cstring(&format!("{NEW}{MUSL_LOADER}"))?));
            b.steps.push(Step::Bind {
                source: cstring(&format!("{OLD}{}", loader.display()))?,
                target: cstring(&format!("{NEW}{MUSL_LOADER}"))?,
            });
        }
        for path in container
            .readable
            .iter()
            .chain(&spec.writable)
            .chain(&spec.secrets)
        {
            b.bind(path)?;
        }
        if let Some(dir) = &spec.working_directory
            && !Path::new(&format!("{NEW}{dir}")).is_absolute()
        {
            return Err(io::Error::other(format!("invalid working directory {dir}")));
        }

        let mut flags = libc::CLONE_NEWNS
            | libc::CLONE_NEWPID
            | libc::CLONE_NEWIPC
            | libc::CLONE_NEWUTS
            | libc::CLONE_NEWCGROUP;
        let loopback = container.network == ContainerNetwork::None;
        if loopback {
            flags |= libc::CLONE_NEWNET;
        }
        let writable = spec
            .writable
            .iter()
            .map(String::as_str)
            .chain(["/tmp", "/dev/shm"])
            .map(cstring)
            .collect::<io::Result<_>>()?;
        Ok(Self {
            flags,
            host_name: cstring(id)?,
            loopback,
            cgroup_procs: cgroup
                .map(|dir| CString::new(dir.join("cgroup.procs").as_os_str().as_bytes()))
                .transpose()
                .map_err(|_| io::Error::other("NUL in cgroup path"))?,
            steps: b.steps,
            writable,
            filter: seccomp_filter(&container.system_calls)?,
        })
    }

    /// Join the cgroup and create the namespaces (in the process steelman
    /// started). In a user namespace (`userns` maps, when not run as
    /// root) the namespaces belong to it.
    ///
    /// # Safety
    /// Only between `fork` and `execve`.
    pub(crate) unsafe fn unshare(&self, userns: Option<(&CStr, &CStr)>) -> io::Result<()> {
        unsafe {
            if let Some(procs) = &self.cgroup_procs {
                write_file(procs, b"0")?;
            }
            if let Some((uid_map, gid_map)) = userns {
                check(libc::unshare(libc::CLONE_NEWUSER))?;
                write_file(c"/proc/self/setgroups", b"deny")?;
                write_file(c"/proc/self/uid_map", uid_map.to_bytes())?;
                write_file(c"/proc/self/gid_map", gid_map.to_bytes())?;
            }
            check(libc::unshare(self.flags))
        }
    }

    /// Split into the waiting process (which never returns), the
    /// container's PID 1 (which builds the root, then forks the service and
    /// never returns) and the service, for which this returns.
    ///
    /// # Safety
    /// Only between `fork` and `execve`, after [`Plan::unshare`].
    pub(crate) unsafe fn enter(&self) -> io::Result<()> {
        unsafe {
            let init = libc::fork();
            if init < 0 {
                return Err(io::Error::last_os_error());
            }
            if init > 0 {
                wait_and_mirror(init);
            }
            // PID 1 of the container.
            self.build_root()?;
            check(libc::sethostname(
                self.host_name.as_ptr(),
                self.host_name.to_bytes().len(),
            ))?;
            if self.loopback {
                loopback_up()?;
            }
            let service = libc::fork();
            if service < 0 {
                return Err(io::Error::last_os_error());
            }
            if service > 0 {
                reap_until(service);
            }
            Ok(())
        }
    }

    unsafe fn build_root(&self) -> io::Result<()> {
        unsafe {
            let none = std::ptr::null::<libc::c_char>();
            check(libc::mount(
                none,
                c"/".as_ptr(),
                none,
                libc::MS_REC | libc::MS_PRIVATE,
                std::ptr::null(),
            ))?;
            check(libc::mount(
                c"tmpfs".as_ptr(),
                STAGING.as_ptr(),
                c"tmpfs".as_ptr(),
                libc::MS_NOSUID | libc::MS_NODEV,
                c"mode=0755".as_ptr().cast(),
            ))?;
            check(libc::mkdir(c"/tmp/oldroot".as_ptr(), 0o755))?;
            check(libc::syscall(
                libc::SYS_pivot_root,
                STAGING.as_ptr(),
                c"/tmp/oldroot".as_ptr(),
            ) as libc::c_int)?;
            check(libc::chdir(c"/".as_ptr()))?;
            for step in &self.steps {
                self.run(step)?;
            }
            // The new root replaces the staging root, and the machine's
            // root (under it) is detached.
            check(libc::chdir(c"/newroot".as_ptr()))?;
            check(
                libc::syscall(libc::SYS_pivot_root, c".".as_ptr(), c".".as_ptr()) as libc::c_int,
            )?;
            check(libc::umount2(c".".as_ptr(), libc::MNT_DETACH))?;
            check(libc::chdir(c"/".as_ptr()))?;
            mount_setattr(c"/", MOUNT_ATTR_RDONLY | MOUNT_ATTR_NOSUID, 0)?;
            for path in &self.writable {
                mount_setattr(path, 0, MOUNT_ATTR_RDONLY)?;
            }
            Ok(())
        }
    }

    unsafe fn run(&self, step: &Step) -> io::Result<()> {
        unsafe {
            match step {
                Step::Mkdir(path) => {
                    if libc::mkdir(path.as_ptr(), 0o755) != 0 {
                        let e = io::Error::last_os_error();
                        if e.raw_os_error() != Some(libc::EEXIST) {
                            return Err(e);
                        }
                    }
                    Ok(())
                }
                Step::Touch(path) => {
                    let fd = libc::open(
                        path.as_ptr(),
                        libc::O_WRONLY | libc::O_CREAT | libc::O_CLOEXEC,
                        0o644,
                    );
                    if fd < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    libc::close(fd);
                    Ok(())
                }
                Step::Bind { source, target } => check(libc::mount(
                    source.as_ptr(),
                    target.as_ptr(),
                    std::ptr::null(),
                    libc::MS_BIND | libc::MS_REC,
                    std::ptr::null(),
                )),
                Step::Tmpfs {
                    target,
                    data,
                    flags,
                } => check(libc::mount(
                    c"tmpfs".as_ptr(),
                    target.as_ptr(),
                    c"tmpfs".as_ptr(),
                    *flags,
                    data.as_ptr().cast(),
                )),
                Step::Proc(target) => check(libc::mount(
                    c"proc".as_ptr(),
                    target.as_ptr(),
                    c"proc".as_ptr(),
                    libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                    std::ptr::null(),
                )),
                Step::Write { path, bytes } => {
                    let fd = libc::open(
                        path.as_ptr(),
                        libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                        0o644,
                    );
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
                Step::Symlink { target, path } => {
                    check(libc::symlink(target.as_ptr(), path.as_ptr()))
                }
            }
        }
    }

    /// Install the system call filter: last, just before `execve`, after
    /// `no_new_privs`.
    ///
    /// # Safety
    /// Only between `fork` and `execve`.
    pub(crate) unsafe fn filter(&self) -> io::Result<()> {
        let program = libc::sock_fprog {
            len: self.filter.len() as libc::c_ushort,
            filter: self.filter.as_ptr() as *mut libc::sock_filter,
        };
        unsafe {
            check(libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER as libc::c_ulong,
                &program as *const libc::sock_fprog as libc::c_ulong,
                0,
                0,
            ))
        }
    }
}

/// Close every inherited descriptor: the waiting processes hold none, so
/// steelman sees the service's exec (or its failure) and the end of its
/// output when the service does.
unsafe fn close_all() {
    unsafe {
        libc::syscall(libc::SYS_close_range, 0u32, u32::MAX, 0u32);
    }
}

/// The process steelman started: wait for the container's PID 1 and exit
/// as it did. Signals steelman sends the service's process group reach
/// the service itself; this process ignores them.
unsafe fn wait_and_mirror(child: libc::pid_t) -> ! {
    unsafe {
        close_all();
        for signal in [
            libc::SIGTERM,
            libc::SIGINT,
            libc::SIGHUP,
            libc::SIGQUIT,
            libc::SIGUSR1,
            libc::SIGUSR2,
            libc::SIGPIPE,
        ] {
            libc::signal(signal, libc::SIG_IGN);
        }
        let mut status = 0;
        loop {
            let rc = libc::waitpid(child, &mut status, 0);
            if rc == child {
                break;
            }
            if rc < 0 && *libc::__errno_location() != libc::EINTR {
                libc::_exit(1);
            }
        }
        if libc::WIFSIGNALED(status) {
            let signal = libc::WTERMSIG(status);
            libc::signal(signal, libc::SIG_DFL);
            libc::kill(libc::getpid(), signal);
            libc::_exit(128 + signal);
        }
        libc::_exit(libc::WEXITSTATUS(status))
    }
}

/// The container's PID 1: reap every process until the service exits,
/// then exit with its status (a signal `n` as 128 + `n`, since PID 1 cannot
/// be killed by its own signal); the kernel then kills the rest.
unsafe fn reap_until(service: libc::pid_t) -> ! {
    unsafe {
        close_all();
        let mut status = 0;
        loop {
            let rc = libc::waitpid(-1, &mut status, 0);
            if rc == service {
                if libc::WIFSIGNALED(status) {
                    libc::_exit(128 + libc::WTERMSIG(status));
                }
                libc::_exit(libc::WEXITSTATUS(status));
            }
            if rc < 0 && *libc::__errno_location() != libc::EINTR {
                libc::_exit(1);
            }
        }
    }
}

/// Bring up the loopback interface of a new network namespace.
unsafe fn loopback_up() -> io::Result<()> {
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut request: libc::ifreq = std::mem::zeroed();
        for (i, byte) in b"lo".iter().enumerate() {
            request.ifr_name[i] = *byte as libc::c_char;
        }
        let mut rc = libc::ioctl(fd, libc::SIOCGIFFLAGS as _, &mut request);
        if rc == 0 {
            request.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
            rc = libc::ioctl(fd, libc::SIOCSIFFLAGS as _, &request);
        }
        let error = io::Error::last_os_error();
        libc::close(fd);
        if rc != 0 { Err(error) } else { Ok(()) }
    }
}

/// x86_64 numbers of the refused system calls.
pub(crate) fn system_call_number(name: &str) -> Option<libc::c_long> {
    Some(match name {
        "acct" => libc::SYS_acct,
        "add_key" => libc::SYS_add_key,
        "adjtimex" => libc::SYS_adjtimex,
        "bpf" => libc::SYS_bpf,
        "clock_adjtime" => libc::SYS_clock_adjtime,
        "clock_settime" => libc::SYS_clock_settime,
        "delete_module" => libc::SYS_delete_module,
        "finit_module" => libc::SYS_finit_module,
        "fsconfig" => libc::SYS_fsconfig,
        "fsmount" => libc::SYS_fsmount,
        "fsopen" => libc::SYS_fsopen,
        "fspick" => libc::SYS_fspick,
        "init_module" => libc::SYS_init_module,
        "io_uring_enter" => libc::SYS_io_uring_enter,
        "io_uring_register" => libc::SYS_io_uring_register,
        "io_uring_setup" => libc::SYS_io_uring_setup,
        "ioperm" => libc::SYS_ioperm,
        "iopl" => libc::SYS_iopl,
        "kcmp" => libc::SYS_kcmp,
        "kexec_file_load" => libc::SYS_kexec_file_load,
        "kexec_load" => libc::SYS_kexec_load,
        "keyctl" => libc::SYS_keyctl,
        "lookup_dcookie" => libc::SYS_lookup_dcookie,
        "mount" => libc::SYS_mount,
        "mount_setattr" => libc::SYS_mount_setattr,
        "move_mount" => libc::SYS_move_mount,
        "name_to_handle_at" => libc::SYS_name_to_handle_at,
        "open_by_handle_at" => libc::SYS_open_by_handle_at,
        "open_tree" => libc::SYS_open_tree,
        "perf_event_open" => libc::SYS_perf_event_open,
        "pivot_root" => libc::SYS_pivot_root,
        "process_vm_readv" => libc::SYS_process_vm_readv,
        "process_vm_writev" => libc::SYS_process_vm_writev,
        "ptrace" => libc::SYS_ptrace,
        "quotactl" => libc::SYS_quotactl,
        "reboot" => libc::SYS_reboot,
        "request_key" => libc::SYS_request_key,
        "setdomainname" => libc::SYS_setdomainname,
        "sethostname" => libc::SYS_sethostname,
        "setns" => libc::SYS_setns,
        "settimeofday" => libc::SYS_settimeofday,
        "swapoff" => libc::SYS_swapoff,
        "swapon" => libc::SYS_swapon,
        "syslog" => libc::SYS_syslog,
        "umount2" => libc::SYS_umount2,
        "unshare" => libc::SYS_unshare,
        _ => return None,
    })
}

const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
const X32_SYSCALL_BIT: u32 = 0x4000_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
/// `clone` flags creating namespaces.
const CLONE_NAMESPACES: u32 = (libc::CLONE_NEWNS
    | libc::CLONE_NEWCGROUP
    | libc::CLONE_NEWUTS
    | libc::CLONE_NEWIPC
    | libc::CLONE_NEWUSER
    | libc::CLONE_NEWPID
    | libc::CLONE_NEWNET
    | 0x80) as u32; // CLONE_NEWTIME

/// The container's seccomp program: refuse (EPERM) the refused system calls
/// not in `allowed`, `clone` creating namespaces unless `unshare` is
/// allowed, `clone3` (ENOSYS, so the C library falls back to `clone`,
/// whose flags the filter can read), and every non-x86_64 system call.
pub(crate) fn seccomp_filter(
    allowed: &std::collections::BTreeSet<String>,
) -> io::Result<Vec<libc::sock_filter>> {
    // A small assembler: jumps name a label, resolved at the end.
    enum Insn {
        Load(u32),
        JumpIfEqual(u32, &'static str),
        JumpIfAtLeast(u32, &'static str),
        JumpIfAnyBit(u32, &'static str),
        Return(u32),
        Label(&'static str),
    }
    let errno = |e: i32| SECCOMP_RET_ERRNO | (e as u32 & 0xffff);
    let namespaces_allowed = allowed.contains("unshare");
    let mut program = vec![
        Insn::Load(4), // arch
        Insn::JumpIfEqual(AUDIT_ARCH_X86_64, "native"),
        Insn::Return(errno(libc::EPERM)),
        Insn::Label("native"),
        Insn::Load(0), // nr
        Insn::JumpIfAtLeast(X32_SYSCALL_BIT, "refuse"),
    ];
    for name in REFUSED_SYSTEM_CALLS {
        if allowed.contains(name) {
            continue;
        }
        let number = system_call_number(name)
            .ok_or_else(|| io::Error::other(format!("no system call number for {name}")))?;
        program.push(Insn::JumpIfEqual(number as u32, "refuse"));
    }
    if !namespaces_allowed {
        program.push(Insn::JumpIfEqual(libc::SYS_clone as u32, "clone"));
        program.push(Insn::JumpIfEqual(libc::SYS_clone3 as u32, "clone3"));
    }
    program.push(Insn::Return(SECCOMP_RET_ALLOW));
    if !namespaces_allowed {
        program.extend([
            Insn::Label("clone"),
            Insn::Load(16), // the low half of args[0], the flags
            Insn::JumpIfAnyBit(CLONE_NAMESPACES, "refuse"),
            Insn::Return(SECCOMP_RET_ALLOW),
            Insn::Label("clone3"),
            Insn::Return(errno(libc::ENOSYS)),
        ]);
    }
    program.extend([Insn::Label("refuse"), Insn::Return(errno(libc::EPERM))]);

    let mut labels = std::collections::BTreeMap::new();
    let mut at = 0usize;
    for insn in &program {
        match insn {
            Insn::Label(name) => {
                labels.insert(*name, at);
            }
            _ => at += 1,
        }
    }
    let mut out = Vec::new();
    for insn in &program {
        let index = out.len();
        let jump = |label: &str| -> io::Result<u8> {
            u8::try_from(labels[label] - index - 1)
                .map_err(|_| io::Error::other("seccomp program too long"))
        };
        let (code, jt, jf, k) = match insn {
            Insn::Label(_) => continue,
            Insn::Load(offset) => (0x20, 0, 0, *offset), // BPF_LD|BPF_W|BPF_ABS
            Insn::JumpIfEqual(value, label) => (0x15, jump(label)?, 0, *value), // BPF_JMP|BPF_JEQ|BPF_K
            Insn::JumpIfAtLeast(value, label) => (0x35, jump(label)?, 0, *value), // BPF_JGE
            Insn::JumpIfAnyBit(value, label) => (0x45, jump(label)?, 0, *value), // BPF_JSET
            Insn::Return(value) => (0x06, 0, 0, *value),                        // BPF_RET|BPF_K
        };
        out.push(libc::sock_filter { code, jt, jf, k });
    }
    Ok(out)
}

//! The machine-level work `steelman` does around the services: at boot,
//! the runtime file systems, the host name, the manifest's file systems
//! and swap, and activation; at shutdown, stopping every process,
//! unmounting, remounting the root file system read-only and powering
//! off, rebooting or halting.

use ruix_common::{ActivationAction, SECRETS_DIR, SystemManifest};
use std::ffi::CString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// How the machine stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    PowerOff,
    Reboot,
    Halt,
}

static REQUESTED: AtomicU8 = AtomicU8::new(0);

/// Ask the main loop to stop the machine.
pub fn request(halt: Halt) {
    let code = match halt {
        Halt::PowerOff => 1,
        Halt::Reboot => 2,
        Halt::Halt => 3,
    };
    REQUESTED.store(code, Ordering::Release);
}

/// The stop requested by a signal or the control socket, if any.
pub fn requested() -> Option<Halt> {
    match REQUESTED.load(Ordering::Acquire) {
        1 => Some(Halt::PowerOff),
        2 => Some(Halt::Reboot),
        3 => Some(Halt::Halt),
        _ => None,
    }
}

extern "C" fn on_signal(signal: libc::c_int) {
    // BusyBox's conventions, so its `reboot`, `poweroff` and `halt` work:
    // SIGTERM reboots, SIGUSR2 powers off, SIGUSR1 halts; the kernel
    // sends SIGINT for Ctrl-Alt-Del, which reboots.
    let code = match signal {
        libc::SIGUSR2 => 1,
        libc::SIGUSR1 => 3,
        _ => 2,
    };
    REQUESTED.store(code, Ordering::Release);
}

/// Install PID 1's stop signals (see [`on_signal`]).
pub fn install_stop_signals() -> io::Result<()> {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGUSR1, libc::SIGUSR2] {
        if unsafe { libc::signal(signal, on_signal as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    // Ctrl-Alt-Del sends SIGINT to PID 1 instead of rebooting at once.
    if std::process::id() == 1 {
        unsafe { libc::reboot(libc::RB_DISABLE_CAD) };
    }
    Ok(())
}

fn cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))
}

fn mount(
    source: &str,
    target: &Path,
    fs_type: &str,
    flags: libc::c_ulong,
    data: &str,
) -> io::Result<()> {
    let source = CString::new(source)?;
    let target = cstring(target)?;
    let fs_type = CString::new(fs_type)?;
    let data = CString::new(data)?;
    let rc = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            fs_type.as_ptr(),
            flags,
            if data.is_empty() {
                std::ptr::null()
            } else {
                data.as_ptr().cast()
            },
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Whether `path` is a mount point (from `/proc/self/mountinfo`).
fn is_mount_point(path: &str) -> bool {
    fs::read_to_string("/proc/self/mountinfo")
        .map(|info| {
            info.lines()
                .any(|line| line.split(' ').nth(4) == Some(path))
        })
        .unwrap_or(false)
}

/// Mount flags and the remaining file-system data for `options`.
pub fn mount_options(options: &[String]) -> (libc::c_ulong, String) {
    let mut flags = 0;
    let mut data = Vec::new();
    for option in options {
        match option.as_str() {
            "defaults" | "rw" => {}
            "ro" => flags |= libc::MS_RDONLY,
            "nosuid" => flags |= libc::MS_NOSUID,
            "nodev" => flags |= libc::MS_NODEV,
            "noexec" => flags |= libc::MS_NOEXEC,
            "noatime" => flags |= libc::MS_NOATIME,
            "nodiratime" => flags |= libc::MS_NODIRATIME,
            "relatime" => flags |= libc::MS_RELATIME,
            "strictatime" => flags |= libc::MS_STRICTATIME,
            "sync" => flags |= libc::MS_SYNCHRONOUS,
            "dirsync" => flags |= libc::MS_DIRSYNC,
            "bind" => flags |= libc::MS_BIND,
            "rbind" => flags |= libc::MS_BIND | libc::MS_REC,
            other => data.push(other),
        }
    }
    (flags, data.join(","))
}

/// The block device for `device`: a path, or `LABEL=<label>` of an ext2/3/4
/// file system or a swap area.
pub fn resolve_device(device: &str) -> io::Result<String> {
    let Some(label) = device.strip_prefix("LABEL=") else {
        return Ok(device.to_owned());
    };
    for entry in fs::read_dir("/sys/class/block")?.flatten() {
        let node = Path::new("/dev").join(entry.file_name());
        let Ok(mut file) = fs::File::open(&node) else {
            continue;
        };
        let mut head = vec![0u8; 1160];
        if file.read_exact(&mut head).is_err() {
            continue;
        }
        let field = |at: usize| {
            let raw = &head[at..at + 16];
            let end = raw.iter().position(|b| *b == 0).unwrap_or(16);
            raw[..end].to_vec()
        };
        // ext2/3/4: the volume name, 16 bytes at 1144 (superblock + 120);
        // swap: the label, 16 bytes at 1052.
        if field(1144) == label.as_bytes() || field(1052) == label.as_bytes() {
            return Ok(node.to_string_lossy().into_owned());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("no device with label {label}"),
    ))
}

/// The manifest's file systems apart from `/`, parents first.
fn file_systems(manifest: &SystemManifest) -> Vec<&ruix_common::FileSystemSpec> {
    let mut list: Vec<_> = manifest
        .file_systems
        .iter()
        .filter(|fs| fs.mount_point != "/")
        .collect();
    list.sort_by_key(|fs| (fs.mount_point.matches('/').count(), fs.mount_point.clone()));
    list
}

/// Check a file system before mounting it: `<check> -p <device>` (the
/// e2fsck and fsck convention). Exit status 0 is clean, 1 corrected, 2
/// corrected but a reboot is advised; 4 or more leaves errors, and the file
/// system is not mounted.
pub fn check_file_system(check: &str, device: &str) -> io::Result<()> {
    let status = Command::new(check)
        .args(["-p", device])
        .stdin(Stdio::null())
        .status()?;
    match status.code() {
        Some(0) => Ok(()),
        Some(code @ (1 | 2)) => {
            eprintln!("steelman: {check} corrected errors on {device} (status {code})");
            Ok(())
        }
        _ => Err(io::Error::other(format!(
            "{check} -p {device} failed ({status}); not mounting it"
        ))),
    }
}

/// The cgroup v2 hierarchy, and the directory service containers' cgroups
/// are created in.
pub const CGROUP_ROOT: &str = "/sys/fs/cgroup";
pub const SERVICES_CGROUP: &str = "/sys/fs/cgroup/services";
/// The controllers containers' limits use.
const CONTROLLERS: [&str; 3] = ["memory", "pids", "cpu"];

/// The services' cgroup directory, when this process is root and steelman
/// set it up.
pub fn services_cgroup() -> Option<PathBuf> {
    let dir = Path::new(SERVICES_CGROUP);
    (unsafe { libc::geteuid() } == 0 && dir.join("cgroup.procs").exists())
        .then(|| dir.to_path_buf())
}

/// Mount cgroup v2 (if the initramfs did not) and create `services`, with
/// the memory, pids and cpu controllers the kernel has enabled for it.
fn setup_cgroups() -> io::Result<()> {
    let root = Path::new(CGROUP_ROOT);
    if !root.join("cgroup.controllers").exists() {
        mount(
            "cgroup2",
            root,
            "cgroup2",
            libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
            "nsdelegate",
        )?;
    }
    let available = fs::read_to_string(root.join("cgroup.controllers"))?;
    let enable: Vec<String> = CONTROLLERS
        .iter()
        .filter(|c| available.split_whitespace().any(|a| a == **c))
        .map(|c| format!("+{c}"))
        .collect();
    let services = Path::new(SERVICES_CGROUP);
    match fs::create_dir(services) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    for dir in [root, services] {
        fs::write(dir.join("cgroup.subtree_control"), enable.join(" "))?;
    }
    Ok(())
}

/// The links devtmpfs lacks and programs expect (`/dev/stdin` names a
/// pipe for `wg set ... preshared-key /dev/stdin`, as Rosenpass runs it):
/// `/dev/fd`, `/dev/stdin`, `/dev/stdout` and `/dev/stderr` into
/// `/proc/self/fd`, as other init systems create them. Existing entries
/// are left alone.
pub fn dev_fd_links(dev: &Path) -> io::Result<()> {
    for (name, target) in [
        ("fd", "/proc/self/fd"),
        ("stdin", "/proc/self/fd/0"),
        ("stdout", "/proc/self/fd/1"),
        ("stderr", "/proc/self/fd/2"),
    ] {
        match std::os::unix::fs::symlink(target, dev.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Pseudo-terminals (Phase 27; terminals such as foot, and SSH sessions
/// with a terminal, need them): devpts on `/dev/pts`, each terminal
/// readable and writable by its owner only (`mode=0600`: no `tty` group
/// writing to others' terminals), and `/dev/ptmx` a link to its
/// multiplexer, replacing devtmpfs's root-only node.
fn pseudo_terminals(dev: &Path) -> io::Result<()> {
    let pts = dev.join("pts");
    match fs::create_dir(&pts) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    if !is_mount_point(&pts.to_string_lossy()) {
        mount(
            "devpts",
            &pts,
            "devpts",
            libc::MS_NOSUID | libc::MS_NOEXEC,
            "mode=0600,ptmxmode=0666",
        )?;
    }
    ptmx_link(dev)
}

/// `/dev/ptmx` as a link to `pts/ptmx`; an existing device node is
/// replaced, a link left alone.
pub fn ptmx_link(dev: &Path) -> io::Result<()> {
    let ptmx = dev.join("ptmx");
    match fs::symlink_metadata(&ptmx) {
        Ok(m) if m.file_type().is_symlink() => return Ok(()),
        Ok(_) => fs::remove_file(&ptmx)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::os::unix::fs::symlink("pts/ptmx", &ptmx)
}

/// Where privileged (setuid) programs are copied at activation
/// (`privileged-program-service-type`): a tmpfs of its own, as `/run` is
/// mounted nosuid.
pub const PRIVILEGED_DIR: &str = "/run/privileged";

/// The mount options of [`PRIVILEGED_DIR`]: no device files, but set-user-ID
/// and executable files allowed.
pub const PRIVILEGED_FLAGS: libc::c_ulong = libc::MS_NODEV;

fn privileged_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .mode(0o755)
        .recursive(true)
        .create(dir)?;
    if !is_mount_point(&dir.to_string_lossy()) {
        mount(
            "tmpfs",
            dir,
            "tmpfs",
            PRIVILEGED_FLAGS,
            "mode=0755,size=16m",
        )?;
    }
    Ok(())
}

/// Boot-time setup as PID 1: a tmpfs `/run`, the RAM-only `/run/secrets`,
/// `/run/privileged` for setuid programs, the `/dev/fd` links,
/// pseudo-terminals (`/dev/pts`),
/// the host name, the manifest's file systems and swap. Returns one
/// message per step that failed; the others still run.
pub fn boot(manifest: &SystemManifest) -> Vec<String> {
    let mut errors = Vec::new();
    let mut note = |what: String, result: io::Result<()>| {
        if let Err(e) = result {
            errors.push(format!("{what}: {e}"));
        }
    };
    if !is_mount_point("/run") {
        note(
            "mount /run".into(),
            mount(
                "tmpfs",
                Path::new("/run"),
                "tmpfs",
                libc::MS_NOSUID | libc::MS_NODEV,
                "mode=0755",
            ),
        );
    }
    note("create /run/ruix".into(), fs::create_dir_all("/run/ruix"));
    note(
        "create /dev/fd and /dev/std*".into(),
        dev_fd_links(Path::new("/dev")),
    );
    note("mount /dev/pts".into(), pseudo_terminals(Path::new("/dev")));
    // ramfs, unlike tmpfs, is never written to swap.
    note(
        format!("create {SECRETS_DIR}"),
        fs::DirBuilder::new()
            .mode(0o711)
            .create(SECRETS_DIR)
            .or_else(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            }),
    );
    if !is_mount_point(SECRETS_DIR) {
        note(
            format!("mount {SECRETS_DIR}"),
            mount(
                "ramfs",
                Path::new(SECRETS_DIR),
                "ramfs",
                libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                "mode=0711",
            ),
        );
    }
    note(
        format!("mount {PRIVILEGED_DIR}"),
        privileged_dir(Path::new(PRIVILEGED_DIR)),
    );
    if let Some(host) = &manifest.host_name {
        let rc = unsafe { libc::sethostname(host.as_ptr().cast(), host.len()) };
        note(
            format!("set host name {host}"),
            if rc == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            },
        );
    }
    note("set up cgroups".into(), setup_cgroups());
    for fs in file_systems(manifest) {
        let target = Path::new(&fs.mount_point);
        let result = (|| {
            if fs.create_mount_point {
                fs::create_dir_all(target)?;
            }
            let device = resolve_device(&fs.device)?;
            if let Some(check) = &fs.check {
                check_file_system(check, &device)?;
            }
            let (flags, data) = mount_options(&fs.options);
            mount(&device, target, &fs.fs_type, flags, &data)
        })();
        note(format!("mount {}", fs.mount_point), result);
    }
    for swap in &manifest.swap_devices {
        let result = resolve_device(swap).and_then(|device| {
            let device = CString::new(device)?;
            if unsafe { libc::swapon(device.as_ptr(), 0) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
        note(format!("swap on {swap}"), result);
    }
    errors
}

/// Run the manifest's activation under `root` (`/` on the machine):
/// create directories (with their owner and mode), links, and run the
/// activation programs. At boot and on every `reload`. Returns one message
/// per failed action.
pub fn activate(root: &Path, manifest: &SystemManifest, log: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let under = |path: &str| root.join(path.trim_start_matches('/'));
    for action in &manifest.activation {
        let result = match action {
            ActivationAction::CreateDirectory {
                path,
                mode,
                owner,
                group,
            } => (|| {
                let dir = under(path);
                fs::create_dir_all(&dir)?;
                fs::set_permissions(&dir, fs::Permissions::from_mode(*mode))?;
                let uid = owner.as_ref().and_then(|o| manifest.account_uid(o));
                let gid = group.as_ref().and_then(|g| manifest.group_gid(g));
                if (uid.is_some() || gid.is_some()) && unsafe { libc::geteuid() } == 0 {
                    std::os::unix::fs::lchown(&dir, uid, gid)?;
                }
                Ok(())
            })()
            .map_err(|e: io::Error| format!("create-directory {path}: {e}")),
            ActivationAction::Link { source, target } => (|| {
                let link = under(target);
                if let Some(parent) = link.parent() {
                    fs::create_dir_all(parent)?;
                    // A directory reached through a link into the store (/lib
                    // is the system profile's lib) is part of a store item.
                    let store = fs::canonicalize(root)
                        .unwrap_or_else(|_| root.to_path_buf())
                        .join("ruix/store");
                    if fs::canonicalize(parent)?.starts_with(&store) {
                        return Err(io::Error::other(format!(
                            "{} is in the store",
                            parent.display()
                        )));
                    }
                }
                let tmp = link.with_file_name(format!(
                    ".{}.ruix-link",
                    link.file_name().unwrap_or_default().to_string_lossy()
                ));
                let _ = fs::remove_file(&tmp);
                std::os::unix::fs::symlink(source, &tmp)?;
                fs::rename(&tmp, &link)
            })()
            .map_err(|e: io::Error| format!("link {target}: {e}")),
            ActivationAction::Copy {
                source,
                target,
                mode,
                owner,
                group,
                if_missing,
            } => {
                let uid = owner.as_ref().and_then(|o| manifest.account_uid(o));
                let gid = group.as_ref().and_then(|g| manifest.group_gid(g));
                let to = under(target);
                if *if_missing && fs::symlink_metadata(&to).is_ok_and(|m| m.len() > 0) {
                    Ok(())
                } else {
                    copy_file(&under(source), &to, *mode, uid, gid)
                        .map_err(|e| format!("copy {target}: {e}"))
                }
            }
            ActivationAction::KernelSetting { path, value } => {
                fs::write(under(path), value).map_err(|e| format!("kernel setting {path}: {e}"))
            }
            ActivationAction::Exec { name, argv, .. } => {
                run_activation(argv, log).map_err(|e| format!("activation {name}: {e}"))
            }
        };
        if let Err(e) = result {
            errors.push(e);
        }
    }
    errors
}

/// Copy `source` to `target` with an owner (root's by default) and mode,
/// under a temporary name first.
fn copy_file(
    source: &Path,
    target: &Path,
    mode: u32,
    uid: Option<u32>,
    gid: Option<u32>,
) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let new = target.with_file_name(format!(".{name}.ruix-new"));
    let _ = fs::remove_file(&new);
    let mut from = fs::File::open(source)?;
    let mut to = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    io::copy(&mut from, &mut to)?;
    if unsafe { libc::geteuid() } == 0 {
        std::os::unix::fs::fchown(&to, uid.or(Some(0)), gid.or(Some(0)))?;
    }
    // After the owner: changing it clears the set-user-ID bit.
    to.set_permissions(fs::Permissions::from_mode(mode))?;
    fs::rename(&new, target)
}

/// Run one activation program, logging its output, for at most two
/// minutes.
fn run_activation(argv: &[String], log: &Path) -> Result<(), String> {
    if let Some(parent) = log.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("open {}: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("exited with {status}"))
            };
        }
        if Instant::now() > until {
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = child.wait();
            return Err("timed out after 120s".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

use std::os::unix::process::CommandExt;

/// Write one secret: `bytes` to `path` (under `root`'s `/run/secrets`)
/// with the given owner and mode, atomically and without following
/// symlinks. Parent directories are created root-owned, mode 0711.
pub fn install_secret(
    root: &Path,
    path: &str,
    uid: u32,
    gid: u32,
    mode: u32,
    bytes: &[u8],
) -> io::Result<()> {
    let relative = path
        .strip_prefix(SECRETS_DIR)
        .and_then(|r| r.strip_prefix('/'))
        .filter(|r| r.split('/').all(|c| !c.is_empty() && c != "." && c != ".."))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{path} is not under {SECRETS_DIR}/"),
            )
        })?;
    let base = root.join(SECRETS_DIR.trim_start_matches('/'));
    // steelman mounts it (RAM only) at boot; never fall back to a disk.
    if !fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is missing (steelman mounts it at boot)", base.display()),
        ));
    }
    let mut dir = base.clone();
    let components: Vec<&str> = relative.split('/').collect();
    for component in &components[..components.len() - 1] {
        dir.push(component);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is not a directory",
                    dir.display()
                )));
            }
            Err(_) => fs::DirBuilder::new().mode(0o711).create(&dir)?,
        }
    }
    let target = dir.join(components[components.len() - 1]);
    let tmp: PathBuf = dir.join(format!(".{}.ruix-new", components[components.len() - 1]));
    let _ = fs::remove_file(&tmp);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    let result = (|| {
        if unsafe { libc::geteuid() } == 0 {
            std::os::unix::fs::fchown(&file, Some(uid), Some(gid))?;
        }
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Reap every exited child without blocking.
pub fn reap_all() {
    loop {
        let mut status = 0;
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid <= 0 {
            if pid < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return;
        }
    }
}

/// Stop every process but this one: SIGTERM, up to five seconds, SIGKILL.
pub fn kill_all() {
    unsafe { libc::kill(-1, libc::SIGTERM) };
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        reap_all();
        if unsafe { libc::kill(-1, 0) } == -1 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    unsafe { libc::kill(-1, libc::SIGKILL) };
    thread::sleep(Duration::from_millis(50));
    reap_all();
}

fn unmount(path: &Path) -> io::Result<()> {
    let c = cstring(path)?;
    for _ in 0..10 {
        if unsafe { libc::umount2(c.as_ptr(), 0) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EBUSY) {
            return Err(error);
        }
        thread::sleep(Duration::from_millis(100));
    }
    // Still busy: detach it, so the root file system can still be
    // remounted read-only.
    if unsafe { libc::umount2(c.as_ptr(), libc::MNT_DETACH) } == 0 {
        Err(io::Error::other("busy; detached"))
    } else {
        Err(io::Error::last_os_error())
    }
}

/// After the services have stopped, as PID 1: stop every other process,
/// turn swap off, unmount the manifest's file systems (children first),
/// remount `/` read-only and sync, then stop the machine. Never returns;
/// on failure the machine idles.
pub fn finish(manifest: &SystemManifest, halt: Halt) -> ! {
    kill_all();
    for swap in &manifest.swap_devices {
        if let Ok(device) = resolve_device(swap).and_then(|d| Ok(CString::new(d)?))
            && unsafe { libc::swapoff(device.as_ptr()) } != 0
        {
            eprintln!("steelman: swap off {swap}: {}", io::Error::last_os_error());
        }
    }
    for fs in file_systems(manifest).into_iter().rev() {
        if let Err(e) = unmount(Path::new(&fs.mount_point)) {
            eprintln!("steelman: unmount {}: {e}", fs.mount_point);
        }
    }
    unsafe { libc::sync() };
    let mut clean = false;
    for _ in 0..10 {
        match mount(
            "",
            Path::new("/"),
            "",
            libc::MS_REMOUNT | libc::MS_RDONLY,
            "",
        ) {
            Ok(()) => {
                clean = true;
                break;
            }
            Err(e) => {
                eprintln!("steelman: remount / read-only: {e}");
                reap_all();
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    if clean {
        eprintln!("steelman: root file system remounted read-only");
    }
    unsafe { libc::sync() };
    let command = match halt {
        Halt::PowerOff => libc::RB_POWER_OFF,
        Halt::Reboot => libc::RB_AUTOBOOT,
        Halt::Halt => libc::RB_HALT_SYSTEM,
    };
    eprintln!("steelman: {halt:?}");
    unsafe { libc::reboot(command) };
    eprintln!(
        "steelman: reboot({halt:?}) failed: {}; idling",
        io::Error::last_os_error()
    );
    loop {
        reap_all();
        thread::sleep(Duration::from_millis(200));
    }
}

/// Suspend to RAM: sync, then write `mem` to `/sys/power/state`, which
/// returns after the machine resumes.
pub fn suspend() -> io::Result<()> {
    unsafe { libc::sync() };
    fs::write("/sys/power/state", b"mem")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_options_split_flags_and_data() {
        let (flags, data) = mount_options(&[
            "nosuid".into(),
            "nodev".into(),
            "size=64m".into(),
            "ro".into(),
            "mode=0755".into(),
        ]);
        assert_eq!(flags, libc::MS_NOSUID | libc::MS_NODEV | libc::MS_RDONLY);
        assert_eq!(data, "size=64m,mode=0755");
    }

    #[test]
    fn secrets_are_written_with_their_mode_and_only_under_the_secrets_dir() {
        let root = tempfile::tempdir().unwrap();
        let uid = unsafe { libc::geteuid() };
        let gid = unsafe { libc::getegid() };
        assert!(install_secret(root.path(), "/run/secrets/a", uid, gid, 0o400, b"x").is_err());
        fs::create_dir_all(root.path().join("run/secrets")).unwrap();
        install_secret(
            root.path(),
            "/run/secrets/cyhm/token",
            uid,
            gid,
            0o400,
            b"t0k3n",
        )
        .unwrap();
        let file = root.path().join("run/secrets/cyhm/token");
        assert_eq!(fs::read(&file).unwrap(), b"t0k3n");
        let meta = fs::metadata(&file).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o400);
        assert_eq!(
            fs::metadata(file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o711
        );
        // Replaced atomically.
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        install_secret(
            root.path(),
            "/run/secrets/cyhm/token",
            uid,
            gid,
            0o440,
            b"new",
        )
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        for bad in [
            "/etc/token",
            "/run/secrets/../x",
            "/run/secrets",
            "/run/secretsx/y",
        ] {
            assert!(
                install_secret(root.path(), bad, uid, gid, 0o400, b"x").is_err(),
                "{bad}"
            );
        }
        // A symlink in a parent position is refused.
        std::os::unix::fs::symlink("/tmp", root.path().join("run/secrets/link")).unwrap();
        assert!(install_secret(root.path(), "/run/secrets/link/x", uid, gid, 0o400, b"x").is_err());
    }

    #[test]
    fn privileged_programs_may_be_setuid_and_executable() {
        assert_eq!(PRIVILEGED_FLAGS & libc::MS_NOSUID, 0);
        assert_eq!(PRIVILEGED_FLAGS & libc::MS_NOEXEC, 0);
        assert_ne!(PRIVILEGED_FLAGS & libc::MS_NODEV, 0);
        assert!(PRIVILEGED_DIR.starts_with("/run/"));
    }

    #[test]
    fn ptmx_becomes_a_link_into_devpts() {
        let dev = tempfile::tempdir().unwrap();
        // devtmpfs's own node, here a plain file.
        std::fs::write(dev.path().join("ptmx"), "").unwrap();
        ptmx_link(dev.path()).unwrap();
        ptmx_link(dev.path()).unwrap();
        assert_eq!(
            std::fs::read_link(dev.path().join("ptmx")).unwrap(),
            Path::new("pts/ptmx")
        );
        let empty = tempfile::tempdir().unwrap();
        ptmx_link(empty.path()).unwrap();
        assert!(empty.path().join("ptmx").is_symlink());
    }

    #[test]
    fn dev_fd_links_point_into_proc_and_keep_existing_entries() {
        let dev = tempfile::tempdir().unwrap();
        std::fs::write(dev.path().join("stderr"), "kept").unwrap();
        dev_fd_links(dev.path()).unwrap();
        dev_fd_links(dev.path()).unwrap();
        assert_eq!(
            std::fs::read_link(dev.path().join("stdin")).unwrap(),
            Path::new("/proc/self/fd/0")
        );
        assert_eq!(
            std::fs::read_link(dev.path().join("fd")).unwrap(),
            Path::new("/proc/self/fd")
        );
        assert_eq!(
            std::fs::read_to_string(dev.path().join("stderr")).unwrap(),
            "kept"
        );
    }

    #[test]
    fn activation_creates_directories_links_and_runs_programs() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("activation.log");
        let manifest = SystemManifest {
            ir_version: 2,
            name: "t".into(),
            activation: vec![
                ActivationAction::CreateDirectory {
                    path: "/var/lib/svc".into(),
                    mode: 0o700,
                    owner: None,
                    group: None,
                },
                ActivationAction::Link {
                    source: "/ruix/current/profile/bin".into(),
                    target: "/usr/bin".into(),
                },
            ],
            ..Default::default()
        };
        assert!(activate(root.path(), &manifest, &log).is_empty());
        let dir = root.path().join("var/lib/svc");
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::read_link(root.path().join("usr/bin")).unwrap(),
            Path::new("/ruix/current/profile/bin")
        );
        // Again: idempotent.
        assert!(activate(root.path(), &manifest, &log).is_empty());
        let failing = SystemManifest {
            activation: vec![ActivationAction::Exec {
                name: "fails".into(),
                argv: vec!["/bin/sh".into(), "-c".into(), "echo nope; exit 3".into()],
                inputs: Default::default(),
                outputs: Default::default(),
            }],
            ..manifest
        };
        let errors = activate(root.path(), &failing, &log);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("activation fails"), "{errors:?}");
        assert!(fs::read_to_string(&log).unwrap().contains("nope"));
    }

    #[test]
    fn activation_copies_files_and_writes_kernel_settings() {
        let root = tempfile::tempdir().unwrap();
        let at = |path: &str| root.path().join(path);
        fs::create_dir_all(at("ruix/store/x")).unwrap();
        fs::create_dir_all(at("sys/module")).unwrap();
        fs::write(at("ruix/store/x/passwd"), "one").unwrap();
        fs::write(at("sys/module/path"), "").unwrap();
        let copy = |target: &str, mode, if_missing| ActivationAction::Copy {
            source: "/ruix/store/x/passwd".into(),
            target: target.into(),
            mode,
            owner: None,
            group: None,
            if_missing,
        };
        let manifest = SystemManifest {
            activation: vec![
                copy("/run/privileged/bin/passwd", 0o4755, false),
                copy("/var/lib/key", 0o600, true),
                ActivationAction::KernelSetting {
                    path: "/sys/module/path".into(),
                    value: "/firmware".into(),
                },
            ],
            ..Default::default()
        };
        let log = at("log");
        assert_eq!(activate(root.path(), &manifest, &log), [""; 0]);
        let program = at("run/privileged/bin/passwd");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!((mode(&program), mode(&at("var/lib/key"))), (0o4755, 0o600));
        assert_eq!(
            fs::read_to_string(at("sys/module/path")).unwrap(),
            "/firmware"
        );
        // Again with other contents: only the plain copy follows.
        fs::write(at("ruix/store/x/passwd"), "two").unwrap();
        assert_eq!(activate(root.path(), &manifest, &log), [""; 0]);
        assert_eq!(fs::read_to_string(&program).unwrap(), "two");
        assert_eq!(fs::read_to_string(at("var/lib/key")).unwrap(), "one");
        // An empty target counts as missing.
        fs::write(at("var/lib/key"), "").unwrap();
        assert_eq!(activate(root.path(), &manifest, &log), [""; 0]);
        assert_eq!(fs::read_to_string(at("var/lib/key")).unwrap(), "two");
        assert_eq!(fs::read_dir(at("run/privileged/bin")).unwrap().count(), 1);
    }

    #[test]
    fn activation_links_never_go_into_the_store() {
        // /lib is the system profile's lib, in the store.
        let root = tempfile::tempdir().unwrap();
        let profile_lib = root.path().join("ruix/store/abc-profile/lib");
        fs::create_dir_all(&profile_lib).unwrap();
        std::os::unix::fs::symlink(&profile_lib, root.path().join("lib")).unwrap();
        let manifest = SystemManifest {
            ir_version: 2,
            name: "t".into(),
            activation: vec![ActivationAction::Link {
                source: "/ruix/store/def-linux/lib/modules".into(),
                target: "/lib/modules".into(),
            }],
            ..Default::default()
        };
        let errors = activate(root.path(), &manifest, &root.path().join("activation.log"));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("is in the store"), "{errors:?}");
        assert_eq!(fs::read_dir(&profile_lib).unwrap().count(), 0);
    }
}

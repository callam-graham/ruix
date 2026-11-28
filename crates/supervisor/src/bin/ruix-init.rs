//! Rust PID 1. As PID 1 this process must never exit: the kernel panics when
//! init dies. Every error after startup is logged and supervision continues;
//! a fatal configuration error leaves init idling (still reaping orphans), and
//! a completed SIGTERM shutdown powers the machine (or PID namespace) off.

use ruix_common::SystemManifest;
use ruix_supervisor::{
    Supervisor, SupervisorConfig, apply_static_files, install_pid1_signal_handlers, serve_control,
    shutdown_requested,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

struct Options {
    manifest: PathBuf,
    socket: PathBuf,
    logs: PathBuf,
}

fn parse_args() -> Result<Options, String> {
    let mut args = env::args_os().skip(1);
    let manifest = args
        .next()
        .ok_or("usage: ruix-init MANIFEST [--socket PATH] [--logs DIR]")?
        .into();
    let mut options = Options {
        manifest,
        socket: PathBuf::from("/run/ruix/ctl.sock"),
        logs: PathBuf::from("/var/log/ruix"),
    };
    while let Some(arg) = args.next() {
        let value = args.next().ok_or("missing option value")?;
        match arg.to_str() {
            Some("--socket") => options.socket = value.into(),
            Some("--logs") => options.logs = value.into(),
            _ => return Err(format!("unknown option {arg:?}")),
        }
    }
    Ok(options)
}

fn load_manifest(path: &Path) -> Result<SystemManifest, String> {
    let bytes = fs::read(path).map_err(|e| format!("read manifest {}: {e}", path.display()))?;
    let manifest: SystemManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("decode manifest JSON: {e}"))?;
    manifest
        .validate()
        .map_err(|e| format!("invalid manifest: {e}"))?;
    Ok(manifest)
}

fn is_pid1() -> bool {
    std::process::id() == 1
}

/// Reap every exited child without blocking.
fn reap_all() {
    loop {
        let mut status = 0;
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid <= 0 {
            if pid < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return;
        }
    }
}

/// PID 1 cannot exit. Keep reaping orphans; honour SIGTERM by powering off
/// when allowed.
fn idle_forever(allow_poweroff: bool) -> ! {
    loop {
        reap_all();
        if allow_poweroff && shutdown_requested() {
            power_off();
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Terminate every remaining process, flush filesystems, and power off. In a
/// PID namespace this terminates the namespace.
fn power_off() -> ! {
    unsafe { libc::kill(-1, libc::SIGTERM) };
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        reap_all();
        if unsafe { libc::kill(-1, 0) } == -1 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    unsafe { libc::kill(-1, libc::SIGKILL) };
    reap_all();
    unsafe {
        libc::sync();
        libc::reboot(libc::RB_POWER_OFF);
    }
    eprintln!(
        "ruix-init: power off failed: {}; halting",
        std::io::Error::last_os_error()
    );
    idle_forever(false)
}

fn fatal(pid1: bool, message: String) -> ExitCode {
    eprintln!("ruix-init: {message}");
    if pid1 {
        eprintln!("ruix-init: cannot continue booting; idling as PID 1");
        idle_forever(true)
    }
    ExitCode::FAILURE
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        eprintln!("ruix-init: recovering poisoned supervisor lock");
        poisoned.into_inner()
    })
}

fn main() -> ExitCode {
    let pid1 = is_pid1();
    let options = match parse_args() {
        Ok(options) => options,
        Err(error) => return fatal(pid1, error),
    };
    if let Err(error) = install_pid1_signal_handlers() {
        eprintln!("ruix-init: install PID 1 signals: {error}");
    }
    let manifest = match load_manifest(&options.manifest) {
        Ok(manifest) => manifest,
        Err(error) => return fatal(pid1, error),
    };
    for error in apply_static_files(Path::new("/"), &manifest.static_files) {
        eprintln!("ruix-init: {error}");
    }
    eprintln!(
        "ruix-init: PID 1 loaded manifest {}",
        options.manifest.display()
    );
    let supervisor = match Supervisor::from_manifest(&manifest, &options.logs) {
        Ok(supervisor) => supervisor.with_config(SupervisorConfig::pid1()),
        Err(error) => return fatal(pid1, format!("load services: {error}")),
    };
    let supervisor = Arc::new(Mutex::new(supervisor));
    let report = lock(&supervisor).start_all();
    for (service, reason) in report.failed.iter().chain(&report.skipped) {
        eprintln!("ruix-init: service {service} not started: {reason}");
    }
    eprintln!(
        "ruix-init: {} services started; control socket {}",
        report.started.len(),
        options.socket.display()
    );
    if let Some(parent) = options.socket.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("ruix-init: create socket directory: {error}");
    }
    let socket_path = options.socket.clone();
    let control_supervisor = supervisor.clone();
    if let Err(error) = thread::Builder::new()
        .name("ruix-control".into())
        .spawn(move || {
            if let Err(error) = serve_control(socket_path, control_supervisor) {
                eprintln!("ruix-init: control socket unavailable: {error}");
            }
        })
    {
        eprintln!("ruix-init: start control socket: {error}");
    }

    while !shutdown_requested() {
        thread::sleep(Duration::from_millis(20));
        for pid in lock(&supervisor).tick().adopted {
            eprintln!("ruix-init: reaped adopted child {pid}");
        }
    }
    eprintln!("ruix-init: shutting down services");
    if let Err(error) = lock(&supervisor).shutdown() {
        eprintln!("ruix-init: shutdown: {error}");
    }
    let _ = fs::remove_file(&options.socket);
    if pid1 {
        power_off();
    }
    lock(&supervisor).tick();
    ExitCode::SUCCESS
}

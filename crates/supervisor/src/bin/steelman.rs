//! Rust PID 1. As PID 1 this process must never exit: the kernel panics when
//! init dies. Every error after startup is logged and supervision continues;
//! a fatal configuration error leaves init idling (still reaping orphans).
//!
//! At boot it mounts a tmpfs `/run` and the RAM-only `/run/secrets`, sets
//! the host name, mounts the manifest's file systems and swap, writes the
//! static files, runs activation and starts the services. A stop request
//! (the control socket's `poweroff`, `reboot` or `halt`, or BusyBox's
//! signals: SIGTERM reboots, SIGUSR2 powers off, SIGUSR1 halts, SIGINT
//! from Ctrl-Alt-Del reboots) stops the services in reverse dependency
//! order, then every other process, unmounts, remounts `/` read-only and
//! stops the machine.

use ruix_common::SystemManifest;
use ruix_supervisor::{
    Supervisor, SupervisorConfig, apply_manifest_files, clock, install_pid1_signal_handlers,
    serve_control, system, system_log,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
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
        .ok_or("usage: steelman MANIFEST [--socket PATH] [--logs DIR]")?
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

/// PID 1 cannot exit. Keep reaping orphans until a stop is requested.
fn idle_forever(manifest: &SystemManifest) -> ! {
    loop {
        system::reap_all();
        if let Some(halt) = system::requested() {
            system::finish(manifest, halt);
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn fatal(pid1: bool, message: String) -> ExitCode {
    eprintln!("steelman: {message}");
    if pid1 {
        eprintln!("steelman: cannot continue booting; idling as PID 1");
        idle_forever(&SystemManifest::default())
    }
    ExitCode::FAILURE
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        eprintln!("steelman: recovering poisoned supervisor lock");
        poisoned.into_inner()
    })
}

fn main() -> ExitCode {
    // The system log's reader (system_log.rs), which PID 1 starts.
    if env::args_os()
        .nth(1)
        .is_some_and(|a| a == system_log::READER)
    {
        return system_log::read_messages();
    }
    let pid1 = is_pid1();
    let options = match parse_args() {
        Ok(options) => options,
        Err(error) => return fatal(pid1, error),
    };
    if let Err(error) = install_pid1_signal_handlers() {
        eprintln!("steelman: install PID 1 signals: {error}");
    }
    let manifest = match load_manifest(&options.manifest) {
        Ok(manifest) => manifest,
        Err(error) => return fatal(pid1, error),
    };
    // Machine setup needs to be PID 1 (and root).
    if pid1 && unsafe { libc::geteuid() } == 0 {
        for error in system::boot(&manifest) {
            eprintln!("steelman: {error}");
        }
    }
    // Once /var is mounted.
    if pid1 {
        if let Err(error) = clock::restore(Path::new(clock::FILE)) {
            eprintln!("steelman: set the clock: {error}");
        }
        let _ = thread::Builder::new().name("clock".into()).spawn(|| {
            loop {
                thread::sleep(clock::INTERVAL);
                if let Err(error) = clock::remember(Path::new(clock::FILE)) {
                    eprintln!("steelman: remember the time: {error}");
                }
            }
        });
    }
    for error in apply_manifest_files(Path::new("/"), &manifest) {
        eprintln!("steelman: {error}");
    }
    for error in system::activate(
        Path::new("/"),
        &manifest,
        &options.logs.join("activation.log"),
    ) {
        eprintln!("steelman: {error}");
    }
    eprintln!(
        "steelman: PID 1 loaded manifest {}",
        options.manifest.display()
    );
    // Before the services, whose messages it takes.
    if pid1 {
        system_log::configure(manifest.system_log);
    }
    let supervisor = match Supervisor::from_manifest(&manifest, &options.logs) {
        Ok(supervisor) => supervisor.with_config(SupervisorConfig::pid1()),
        Err(error) => return fatal(pid1, format!("load services: {error}")),
    };
    let supervisor = Arc::new(Mutex::new(supervisor));
    let report = lock(&supervisor).start_all();
    for (service, reason) in report.failed.iter().chain(&report.skipped) {
        eprintln!("steelman: service {service} not started: {reason}");
    }
    eprintln!(
        "steelman: {} services started; control socket {}",
        report.started.len(),
        options.socket.display()
    );
    if let Some(parent) = options.socket.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("steelman: create socket directory: {error}");
    }
    let socket_path = options.socket.clone();
    let control_supervisor = supervisor.clone();
    if let Err(error) = thread::Builder::new()
        .name("ruix-control".into())
        .spawn(move || {
            if let Err(error) = serve_control(socket_path, control_supervisor) {
                eprintln!("steelman: control socket unavailable: {error}");
            }
        })
    {
        eprintln!("steelman: start control socket: {error}");
    }

    let halt = loop {
        if let Some(halt) = system::requested() {
            break halt;
        }
        thread::sleep(Duration::from_millis(20));
        for pid in lock(&supervisor).tick().adopted {
            eprintln!("steelman: reaped adopted child {pid}");
        }
    };
    eprintln!("steelman: stopping services ({halt:?})");
    let mut supervisor = lock(&supervisor);
    if let Err(error) = supervisor.shutdown() {
        eprintln!("steelman: shutdown: {error}");
    }
    let _ = fs::remove_file(&options.socket);
    if pid1 {
        let _ = clock::remember(Path::new(clock::FILE));
        // Its file is on a file system about to be unmounted.
        system_log::configure(None);
        system::finish(supervisor.manifest(), halt);
    }
    supervisor.tick();
    ExitCode::SUCCESS
}

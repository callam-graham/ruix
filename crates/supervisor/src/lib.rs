//! Runtime service supervision. The runtime graph below is lowered from the
//! `ServiceSpec::requires` edges in a manifest; it is distinct from Steel's
//! composition graph, which merges packages, accounts, files, and services.
//!
//! Child reaping has a single owner. In [`ReapMode::AllChildren`] (PID 1) the
//! supervisor is the only caller of `waitpid(-1)`; every reaped PID is
//! dispatched to the managed service whose leader it was, or recorded as an
//! adopted orphan. Process handles never wait for themselves, so a managed
//! leader's status cannot be consumed by another code path.

use ruix_common::{ServiceSpec, SystemManifest};
use std::os::unix::fs::OpenOptionsExt;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
        process::{CommandExt, ExitStatusExt},
    },
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use thiserror::Error;

pub mod clock;
pub mod container;
pub mod sandbox;
pub mod system;
pub mod system_log;
pub use container::prepare_cgroup;
pub use sandbox::Credentials;

static SIGCHLD_PENDING: AtomicBool = AtomicBool::new(false);
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// How long a one-shot service, or its stop command, may run.
pub const ONE_SHOT_LIMIT: Duration = Duration::from_secs(120);

/// Longest accepted control command, including its newline.
pub const MAX_CONTROL_LINE: usize = 4096;

extern "C" fn sigchld_handler(_: libc::c_int) {
    SIGCHLD_PENDING.store(true, Ordering::Release);
}

/// Configure init-style signals (see [`system::install_stop_signals`]:
/// SIGTERM and SIGINT reboot, SIGUSR2 powers off, SIGUSR1 halts). Services
/// do not inherit these dispositions; the spawner resets every signal to
/// its default before `execve`.
pub fn install_pid1_signal_handlers() -> io::Result<()> {
    system::install_stop_signals()?;
    install_sigchld_handler()
}

pub fn shutdown_requested() -> bool {
    system::requested().is_some()
}

pub fn children_changed() -> bool {
    SIGCHLD_PENDING.load(Ordering::Acquire)
}

/// Install the minimal SIGCHLD notification used by a PID 1 event loop.
/// The handler only sets an atomic flag; waitpid/reaping remains in Rust code.
pub fn install_sigchld_handler() -> io::Result<()> {
    let handler = sigchld_handler as *const () as libc::sighandler_t;
    let result = unsafe { libc::signal(libc::SIGCHLD, handler) };
    if result == libc::SIG_ERR {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum SupervisorError {
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("service {service} failed to start: {reason}")]
    Startup { service: String, reason: String },
    #[error("service {service} failed to stop: {reason}")]
    Stop { service: String, reason: String },
    #[error("service graph contains a cycle")]
    Cycle,
    #[error("process operation failed: {0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    /// SIGTERM was sent and the supervisor is waiting for the leader to exit.
    Stopping,
    /// The leader exited; a restart is scheduled after the current backoff.
    RestartPending,
    StoppedFailed {
        reason: String,
    },
    GaveUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSnapshot {
    pub state: ServiceState,
    pub restart_count: u32,
    pub failure: Option<String>,
    /// Leader PID (and process-group id) while a process is managed.
    pub pid: Option<libc::pid_t>,
}
pub type StateSnapshot = BTreeMap<String, ServiceSnapshot>;

/// Which children the supervisor reaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReapMode {
    /// PID 1 (or a subreaper): `waitpid(-1)` reaps every child; unmanaged
    /// PIDs are recorded as adopted. Nothing else in the process may wait.
    AllChildren,
    /// Embedded use (tests, tools): only managed leader PIDs are waited for.
    ManagedOnly,
}

/// Timing and reaping policy. Defaults suit an embedded supervisor;
/// [`SupervisorConfig::pid1`] selects whole-process reaping.
#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub reap: ReapMode,
    /// IR v1 has no readiness protocol: surviving this window is startup success.
    pub startup_observation: Duration,
    /// Time between SIGTERM and SIGKILL when stopping a service.
    pub stop_grace: Duration,
    /// Time between SIGTERM and SIGKILL for group members left behind by an
    /// exited leader.
    pub group_cleanup_grace: Duration,
    pub restart_backoff_initial: Duration,
    pub restart_backoff_max: Duration,
    /// A service that stays up this long has its restart budget reset.
    pub stability_window: Duration,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            reap: ReapMode::ManagedOnly,
            startup_observation: Duration::from_millis(20),
            stop_grace: Duration::from_secs(10),
            group_cleanup_grace: Duration::from_millis(100),
            restart_backoff_initial: Duration::from_millis(100),
            restart_backoff_max: Duration::from_secs(5),
            stability_window: Duration::from_secs(60),
        }
    }
}

impl SupervisorConfig {
    pub fn pid1() -> Self {
        Self {
            reap: ReapMode::AllChildren,
            ..Self::default()
        }
    }
}

/// A supervised process handle. OS-process handles are never waited on by
/// the handle itself: the supervisor's reaper owns `waitpid`.
pub trait ManagedProcess: Send {
    /// Leader PID, which is also the process-group id. `None` for test
    /// doubles that report exits through [`ManagedProcess::poll_exit`].
    fn pid(&self) -> Option<libc::pid_t>;
    /// Exit reporting for handles without an OS PID.
    fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok(None)
    }
    /// Signal every process in the service's process group; an already-empty
    /// group is not an error.
    fn signal_group(&mut self, signal: libc::c_int) -> io::Result<()>;
    /// Whether any member (including zombies) of the group may still exist.
    fn group_alive(&mut self) -> bool {
        false
    }
}

/// Injectable process boundary used to exercise the engine outside PID 1.
pub trait ProcessSpawner: Send {
    fn spawn(
        &mut self,
        id: &str,
        service: &ServiceSpec,
        credentials: &Credentials,
        log_path: &Path,
    ) -> io::Result<Box<dyn ManagedProcess>>;
}

/// Restore default dispositions and an empty signal mask in the child before
/// `execve`. Ignored dispositions (PID 1 ignores SIGINT) and blocked masks
/// otherwise survive exec. Only async-signal-safe calls are used.
fn reset_child_signals() -> io::Result<()> {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        if libc::pthread_sigmask(libc::SIG_SETMASK, &set, std::ptr::null_mut()) != 0 {
            return Err(io::Error::other("reset signal mask"));
        }
        for signal in 1..=64 {
            if signal == libc::SIGKILL || signal == libc::SIGSTOP {
                continue;
            }
            // Signals reserved by the C library return EINVAL; ignore them.
            libc::signal(signal, libc::SIG_DFL);
        }
    }
    Ok(())
}

/// Spawns real processes. Their output goes through a pipe to a thread
/// that appends it to the service's log, rotating the log at
/// `rotation.size` bytes (`<service>.log.1` is the newest old log).
pub struct CommandSpawner {
    pub rotation: ruix_common::LogRotation,
    /// The cgroup (v2) directory containers' cgroups are created in, if
    /// the machine has one (`/sys/fs/cgroup/services` under steelman).
    pub cgroup_root: Option<PathBuf>,
}

impl Default for CommandSpawner {
    fn default() -> Self {
        Self {
            rotation: ruix_common::LogRotation::DEFAULT,
            cgroup_root: None,
        }
    }
}

/// Copy `from` to the log at `path`, rotating it.
fn copy_rotating(
    mut from: impl Read,
    mut file: File,
    path: PathBuf,
    rotation: ruix_common::LogRotation,
    mode: u32,
) {
    let mut size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = [0u8; 8192];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        if size > 0 && size + n as u64 > rotation.size {
            let name = |i: u32| PathBuf::from(format!("{}.{i}", path.display()));
            let _ = fs::remove_file(name(rotation.keep));
            for i in (1..rotation.keep).rev() {
                let _ = fs::rename(name(i), name(i + 1));
            }
            let _ = fs::rename(&path, name(1));
            match OpenOptions::new()
                .create(true)
                .append(true)
                .mode(mode)
                .open(&path)
            {
                Ok(new) => {
                    file = new;
                    size = 0;
                }
                Err(e) => {
                    eprintln!("ruix-supervisor: rotate {}: {e}", path.display());
                    return;
                }
            }
        }
        if file.write_all(&buf[..n]).is_ok() {
            size += n as u64;
        }
    }
}
impl ProcessSpawner for CommandSpawner {
    fn spawn(
        &mut self,
        _id: &str,
        spec: &ServiceSpec,
        credentials: &Credentials,
        log_path: &Path,
    ) -> io::Result<Box<dyn ManagedProcess>> {
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Append: a restart must not erase the output explaining the crash.
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)?;
        let (reader, writer) = io::pipe()?;
        let mut cmd = Command::new(&spec.command[0]);
        cmd.args(&spec.command[1..])
            .envs(&spec.environment)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        // Each service owns a process group. Descendants inherit the group, so
        // stop/failure cleanup cannot leave daemonized workers behind.
        cmd.process_group(0);
        let cgroup = match (&spec.container, &self.cgroup_root) {
            (Some(container), Some(root)) => Some(container::prepare_cgroup(root, _id, container)?),
            (Some(container), None) if container.limits() => {
                return Err(io::Error::other(
                    "container limits need cgroup v2 (steelman mounts it at /sys/fs/cgroup)",
                ));
            }
            _ => None,
        };
        let sandbox = sandbox::Prepared::new(_id, spec, credentials, cgroup.as_deref())?;
        unsafe {
            cmd.pre_exec(move || {
                reset_child_signals()?;
                if sandbox.needed() {
                    sandbox.enter()?;
                }
                Ok(())
            });
        }
        // The std `Child` is dropped without waiting; the supervisor reaps.
        let child = cmd.spawn()?;
        // Close this process's copies of the pipe's write end.
        drop(cmd);
        let (path, rotation) = (log_path.to_path_buf(), self.rotation);
        thread::Builder::new()
            .name(format!("log-{_id}"))
            .spawn(move || copy_rotating(reader, log, path, rotation, 0o644))?;
        Ok(Box::new(ChildProcess {
            pgid: child.id() as libc::pid_t,
            group_gone: false,
        }))
    }
}

struct ChildProcess {
    pgid: libc::pid_t,
    group_gone: bool,
}

impl ManagedProcess for ChildProcess {
    fn pid(&self) -> Option<libc::pid_t> {
        Some(self.pgid)
    }
    fn signal_group(&mut self, signal: libc::c_int) -> io::Result<()> {
        // Once the group has been observed empty its id may be reused, so it
        // is never signalled again.
        if self.group_gone {
            return Ok(());
        }
        if unsafe { libc::kill(-self.pgid, signal) } == -1 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                self.group_gone = true;
                return Ok(());
            }
            return Err(error);
        }
        Ok(())
    }
    fn group_alive(&mut self) -> bool {
        if self.group_gone {
            return false;
        }
        if unsafe { libc::kill(-self.pgid, 0) } == 0 {
            return true;
        }
        if io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            self.group_gone = true;
            false
        } else {
            true
        }
    }
}

struct RuntimeService {
    spec: ServiceSpec,
    credentials: Credentials,
    state: ServiceState,
    restart_count: u32,
    failure: Option<String>,
    process: Option<Box<dyn ManagedProcess>>,
    started_at: Option<Instant>,
    next_restart_at: Option<Instant>,
    backoff: Duration,
}

/// Outcome of [`Supervisor::start_all`]. Independent services start even when
/// another service fails; only dependents of a failed service are skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartReport {
    pub started: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub skipped: Vec<(String, String)>,
}

impl StartReport {
    pub fn is_success(&self) -> bool {
        self.failed.is_empty() && self.skipped.is_empty()
    }
    pub fn into_result(self) -> Result<(), SupervisorError> {
        match self.failed.into_iter().chain(self.skipped).next() {
            None => Ok(()),
            Some((service, reason)) => Err(SupervisorError::Startup { service, reason }),
        }
    }
}

/// What [`Supervisor::reconfigure`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconfigureReport {
    /// Unchanged services left running.
    pub kept: Vec<String>,
    /// Services stopped because they were removed or changed, or require one.
    pub stopped: Vec<String>,
    /// Services started from the new manifest.
    pub started: Vec<String>,
}

/// Result of one supervision pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    /// Unmanaged (adopted) PIDs reaped since the previous report.
    pub adopted: Vec<libc::pid_t>,
}

pub struct Supervisor<S: ProcessSpawner = CommandSpawner> {
    services: BTreeMap<String, RuntimeService>,
    order: Vec<String>,
    log_root: PathBuf,
    spawner: S,
    config: SupervisorConfig,
    adopted: Vec<libc::pid_t>,
    /// Where `reload` writes a manifest's static files (`/` in PID 1).
    static_root: PathBuf,
    /// The manifest the services come from (the latest reloaded).
    manifest: SystemManifest,
}

impl Supervisor<CommandSpawner> {
    pub fn from_manifest(
        manifest: &SystemManifest,
        log_root: impl Into<PathBuf>,
    ) -> Result<Self, SupervisorError> {
        let spawner = CommandSpawner {
            rotation: manifest
                .log_rotation
                .unwrap_or(ruix_common::LogRotation::DEFAULT),
            cgroup_root: system::services_cgroup(),
        };
        Self::from_manifest_with_spawner(manifest, log_root, spawner)
    }
}

impl<S: ProcessSpawner> Supervisor<S> {
    pub fn from_manifest_with_spawner(
        manifest: &SystemManifest,
        log_root: impl Into<PathBuf>,
        spawner: S,
    ) -> Result<Self, SupervisorError> {
        manifest
            .validate()
            .map_err(|e| SupervisorError::Manifest(e.to_string()))?;
        // This graph contains only lowered runtime `requires` edges. Steel
        // composition has already produced the manifest and is not traversed here.
        let order = topological_order(&manifest.services)?;
        let config = SupervisorConfig::default();
        let services = manifest
            .services
            .iter()
            .map(|(id, spec)| {
                Ok((
                    id.clone(),
                    RuntimeService {
                        spec: spec.clone(),
                        credentials: Credentials::of(manifest, spec)
                            .map_err(SupervisorError::Manifest)?,
                        state: ServiceState::Stopped,
                        restart_count: 0,
                        failure: None,
                        process: None,
                        started_at: None,
                        next_restart_at: None,
                        backoff: config.restart_backoff_initial,
                    },
                ))
            })
            .collect::<Result<_, SupervisorError>>()?;
        Ok(Self {
            services,
            order,
            log_root: log_root.into(),
            spawner,
            config,
            adopted: Vec::new(),
            static_root: PathBuf::from("/"),
            manifest: manifest.clone(),
        })
    }

    /// The manifest the services come from.
    pub fn manifest(&self) -> &SystemManifest {
        &self.manifest
    }

    /// Stop `id` (and what requires it), then start them again.
    pub fn restart(&mut self, id: &str) -> Result<(), SupervisorError> {
        self.stop(id)?;
        self.start(id)
    }

    /// Run the action `action` of service `id` with the service's account,
    /// environment and sandbox, for at most a minute; returns its exit
    /// status and output (at most 64 KiB).
    pub fn run_action(&mut self, id: &str, action: &str) -> Result<String, SupervisorError> {
        let svc = self
            .services
            .get(id)
            .ok_or_else(|| SupervisorError::Manifest(format!("unknown service {id}")))?;
        let argv = svc.spec.actions.get(action).ok_or_else(|| {
            SupervisorError::Manifest(format!("service {id} has no action {action}"))
        })?;
        let argv = argv.clone();
        let (status, output) = self.run_with(id, &argv, Duration::from_secs(60))?;
        let status = status.map_or_else(|| "killed after 60s".to_string(), |s| s.to_string());
        Ok(format!("{status}\n{}", String::from_utf8_lossy(&output)))
    }

    /// Run `argv` with service `id`'s account, environment and sandbox for
    /// at most `limit`: its exit status (`None` if killed at the limit) and
    /// output (at most 64 KiB).
    fn run_with(
        &self,
        id: &str,
        argv: &[String],
        limit: Duration,
    ) -> io::Result<(Option<ExitStatus>, Vec<u8>)> {
        let svc = &self.services[id];
        // Actions run in a container of their own, outside the service's
        // cgroup.
        let prepared = sandbox::Prepared::new(id, &svc.spec, &svc.credentials, None)?;
        let (mut reader, writer) = io::pipe()?;
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .envs(&svc.spec.environment)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .process_group(0);
        unsafe {
            cmd.pre_exec(move || {
                reset_child_signals()?;
                if prepared.needed() {
                    prepared.enter()?;
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        drop(cmd);
        let output = thread::spawn(move || {
            let mut out = Vec::new();
            let _ = (&mut reader).take(64 << 10).read_to_end(&mut out);
            let _ = io::copy(&mut reader, &mut io::sink());
            out
        });
        let until = Instant::now() + limit;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if Instant::now() > until {
                unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                let _ = child.wait();
                break None;
            }
            thread::sleep(Duration::from_millis(10));
        };
        // The group may hold the pipe open: end it.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        Ok((status, output.join().unwrap_or_default()))
    }

    pub fn with_config(mut self, config: SupervisorConfig) -> Self {
        for svc in self.services.values_mut() {
            svc.backoff = config.restart_backoff_initial;
        }
        self.config = config;
        self
    }

    /// Write the static files of reloaded manifests under `root`.
    pub fn with_static_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.static_root = root.into();
        self
    }

    pub fn config(&self) -> &SupervisorConfig {
        &self.config
    }

    /// Start every service in dependency order. A failure is recorded and
    /// the remaining independent services are still started.
    pub fn start_all(&mut self) -> StartReport {
        let mut report = StartReport::default();
        for id in self.order.clone() {
            if matches!(self.services[&id].state, ServiceState::Running) {
                report.started.push(id);
                continue;
            }
            let blocked = self.services[&id]
                .spec
                .requires
                .iter()
                .find(|dep| !matches!(self.services[*dep].state, ServiceState::Running))
                .cloned();
            if let Some(dep) = blocked {
                let reason = format!("prerequisite {dep} did not start");
                let svc = self.service_mut(&id);
                svc.state = ServiceState::Stopped;
                svc.failure = Some(reason.clone());
                report.skipped.push((id, reason));
                continue;
            }
            match self.start_one(&id) {
                Ok(()) => report.started.push(id),
                Err(SupervisorError::Startup { reason, .. }) => report.failed.push((id, reason)),
                Err(other) => report.failed.push((id, other.to_string())),
            }
        }
        report
    }

    fn service_mut(&mut self, id: &str) -> &mut RuntimeService {
        self.services
            .get_mut(id)
            .expect("service ids come from the validated manifest")
    }

    fn startup_failure(&mut self, id: &str, reason: String) -> SupervisorError {
        let svc = self.service_mut(id);
        svc.state = ServiceState::StoppedFailed {
            reason: reason.clone(),
        };
        svc.failure = Some(reason.clone());
        svc.started_at = None;
        SupervisorError::Startup {
            service: id.into(),
            reason,
        }
    }

    fn start_one(&mut self, id: &str) -> Result<(), SupervisorError> {
        let path = self.log_root.join(format!("{id}.log"));
        let (spec, credentials) = {
            let svc = self.service_mut(id);
            svc.state = ServiceState::Starting;
            svc.next_restart_at = None;
            svc.failure = None;
            (svc.spec.clone(), svc.credentials.clone())
        };
        if let Some(secret) = sandbox::missing_secret(&self.static_root, &spec) {
            return Err(self.startup_failure(
                id,
                format!("secret {secret} is missing (send it with `ruix deploy --secrets`)"),
            ));
        }
        let process = match self.spawner.spawn(id, &spec, &credentials, &path) {
            Ok(process) => process,
            Err(e) => return Err(self.startup_failure(id, e.to_string())),
        };
        let now = Instant::now();
        {
            let svc = self.service_mut(id);
            svc.process = Some(process);
            svc.started_at = Some(now);
        }
        let one_shot = spec.one_shot;
        let until = if one_shot {
            now + ONE_SHOT_LIMIT
        } else {
            now + self.config.startup_observation
        };
        loop {
            let mut own = None;
            for (exited, status) in self.collect_exits() {
                if exited == id {
                    own = Some(status);
                } else {
                    self.handle_exit(&exited, status);
                }
            }
            if let Some(status) = own {
                // The leader may have exited after forking workers. Clean
                // its process group even though startup itself failed.
                if let Some(mut process) = self.service_mut(id).process.take() {
                    cleanup_group(&mut *process, self.config.group_cleanup_grace);
                }
                if one_shot && status.is_some_and(|s| s.success()) {
                    // Done: up without a process.
                    let svc = self.service_mut(id);
                    svc.state = ServiceState::Running;
                    svc.started_at = None;
                    return Ok(());
                }
                if one_shot {
                    return Err(self.startup_failure(
                        id,
                        format!("one-shot failed ({})", describe_status(status)),
                    ));
                }
                return Err(self.startup_failure(
                    id,
                    format!("exited during startup ({})", describe_status(status)),
                ));
            }
            if Instant::now() >= until {
                if one_shot {
                    if let Some(mut process) = self.service_mut(id).process.take() {
                        let _ = process.signal_group(libc::SIGKILL);
                        cleanup_group(&mut *process, self.config.group_cleanup_grace);
                    }
                    return Err(self.startup_failure(
                        id,
                        format!("one-shot still running after {}s", ONE_SHOT_LIMIT.as_secs()),
                    ));
                }
                self.service_mut(id).state = ServiceState::Running;
                return Ok(());
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn service_for_pid(&self, pid: libc::pid_t) -> Option<String> {
        self.services
            .iter()
            .find(|(_, s)| s.process.as_ref().and_then(|p| p.pid()) == Some(pid))
            .map(|(id, _)| id.clone())
    }

    /// Reap exited children. Returns managed exits; adopted PIDs are queued
    /// for the next [`TickReport`]. A `None` status means the status was
    /// unavailable (for example ECHILD after another waiter took it).
    fn collect_exits(&mut self) -> Vec<(String, Option<ExitStatus>)> {
        let mut exits = Vec::new();
        for (id, svc) in &mut self.services {
            if let Some(process) = svc.process.as_mut()
                && process.pid().is_none()
            {
                match process.poll_exit() {
                    Ok(Some(status)) => exits.push((id.clone(), Some(status))),
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("ruix-supervisor: poll {id}: {error}");
                        exits.push((id.clone(), None));
                    }
                }
            }
        }
        match self.config.reap {
            ReapMode::AllChildren => loop {
                let mut status = 0;
                let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                if pid > 0 {
                    let status = ExitStatus::from_raw(status);
                    match self.service_for_pid(pid) {
                        Some(id) => exits.push((id, Some(status))),
                        None => self.adopted.push(pid),
                    }
                } else if pid == 0 {
                    break;
                } else {
                    let error = io::Error::last_os_error();
                    match error.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::ECHILD) => break,
                        _ => {
                            eprintln!("ruix-supervisor: waitpid: {error}");
                            break;
                        }
                    }
                }
            },
            ReapMode::ManagedOnly => {
                for (id, svc) in &self.services {
                    let Some(pid) = svc.process.as_ref().and_then(|p| p.pid()) else {
                        continue;
                    };
                    loop {
                        let mut status = 0;
                        let result = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
                        if result > 0 {
                            exits.push((id.clone(), Some(ExitStatus::from_raw(status))));
                        } else if result < 0 {
                            let error = io::Error::last_os_error();
                            if error.raw_os_error() == Some(libc::EINTR) {
                                continue;
                            }
                            // ECHILD: the status was taken elsewhere. The
                            // leader is gone either way; record it as exited.
                            eprintln!("ruix-supervisor: waitpid {id} ({pid}): {error}");
                            exits.push((id.clone(), None));
                        }
                        break;
                    }
                }
            }
        }
        exits
    }

    /// Record a managed leader's exit: clean its process group, then either
    /// finish a stop or apply the restart policy.
    fn handle_exit(&mut self, id: &str, status: Option<ExitStatus>) {
        let grace = self.config.group_cleanup_grace;
        let svc = self.service_mut(id);
        let Some(mut process) = svc.process.take() else {
            return;
        };
        cleanup_group(&mut *process, grace);
        drop(process);
        let svc = self.service_mut(id);
        svc.started_at = None;
        match svc.state {
            ServiceState::Stopping | ServiceState::Stopped => svc.state = ServiceState::Stopped,
            _ => {
                let reason = format!("process exited ({})", describe_status(status));
                svc.failure = Some(reason);
                self.schedule_restart(id);
            }
        }
    }

    fn schedule_restart(&mut self, id: &str) {
        let max = self.config.restart_backoff_max;
        let svc = self.service_mut(id);
        if svc.restart_count < svc.spec.restart_limit {
            svc.restart_count += 1;
            svc.state = ServiceState::RestartPending;
            svc.next_restart_at = Some(Instant::now() + svc.backoff);
            svc.backoff = (svc.backoff * 2).min(max);
        } else {
            svc.state = ServiceState::GaveUp;
            svc.next_restart_at = None;
        }
    }

    /// One non-blocking supervision pass (apart from bounded startup
    /// observation of due restarts): reap and dispatch exits, reset the
    /// restart budget of stable services, and run due restarts.
    pub fn tick(&mut self) -> TickReport {
        SIGCHLD_PENDING.store(false, Ordering::Release);
        for (id, status) in self.collect_exits() {
            self.handle_exit(&id, status);
        }
        let now = Instant::now();
        let window = self.config.stability_window;
        let initial = self.config.restart_backoff_initial;
        for svc in self.services.values_mut() {
            if svc.state == ServiceState::Running
                && svc
                    .started_at
                    .is_some_and(|t| now.duration_since(t) >= window)
            {
                svc.restart_count = 0;
                svc.backoff = initial;
            }
        }
        for id in self.order.clone() {
            let svc = &self.services[&id];
            if svc.state == ServiceState::RestartPending
                && svc.next_restart_at.is_none_or(|t| t <= now)
                && self.start_one(&id).is_err()
            {
                self.schedule_restart(&id);
            }
        }
        TickReport {
            adopted: std::mem::take(&mut self.adopted),
        }
    }

    /// Wait up to `timeout` for SIGCHLD, then run one [`Supervisor::tick`].
    pub fn wait_and_tick(&mut self, timeout: Duration) -> TickReport {
        let until = Instant::now() + timeout;
        while !SIGCHLD_PENDING.load(Ordering::Acquire) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.tick()
    }

    /// Gracefully stop one service: SIGTERM to the group, wait up to
    /// `stop_grace` for the leader, then SIGKILL.
    fn stop_one(&mut self, id: &str) -> Result<(), SupervisorError> {
        let grace = self.config.stop_grace;
        let svc = self.service_mut(id);
        svc.next_restart_at = None;
        let Some(process) = svc.process.as_mut() else {
            // A completed one-shot is undone by its stop command.
            let undo = (svc.spec.one_shot && svc.state == ServiceState::Running)
                .then(|| svc.spec.stop_command.clone())
                .filter(|c| !c.is_empty());
            svc.state = ServiceState::Stopped;
            if let Some(argv) = undo {
                match self.run_with(id, &argv, ONE_SHOT_LIMIT) {
                    Ok((status, output)) => {
                        let log = self.log_root.join(format!("{id}.log"));
                        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log)
                        {
                            let _ = file.write_all(&output);
                        }
                        if !status.is_some_and(|s| s.success()) {
                            eprintln!("ruix-supervisor: stop command of {id} failed");
                        }
                    }
                    Err(e) => eprintln!("ruix-supervisor: stop command of {id}: {e}"),
                }
            }
            return Ok(());
        };
        svc.state = ServiceState::Stopping;
        if let Err(error) = process.signal_group(libc::SIGTERM) {
            eprintln!("ruix-supervisor: SIGTERM {id}: {error}");
        }
        let deadline = Instant::now() + grace;
        let hard_deadline = deadline + Duration::from_secs(5);
        let mut killed = false;
        loop {
            for (exited, status) in self.collect_exits() {
                self.handle_exit(&exited, status);
            }
            if self.services[id].process.is_none() {
                return Ok(());
            }
            let now = Instant::now();
            if !killed && now >= deadline {
                killed = true;
                if let Some(process) = self.service_mut(id).process.as_mut()
                    && let Err(error) = process.signal_group(libc::SIGKILL)
                {
                    eprintln!("ruix-supervisor: SIGKILL {id}: {error}");
                }
            }
            if now >= hard_deadline {
                let reason = "leader did not exit after SIGKILL".to_string();
                let svc = self.service_mut(id);
                svc.state = ServiceState::StoppedFailed {
                    reason: reason.clone(),
                };
                svc.failure = Some(reason.clone());
                return Err(SupervisorError::Stop {
                    service: id.into(),
                    reason,
                });
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Stop every service in reverse dependency order. Every service is
    /// attempted; the first error is returned after all have been processed.
    pub fn shutdown(&mut self) -> Result<(), SupervisorError> {
        let mut first = None;
        for id in self.order.clone().into_iter().rev() {
            if let Err(error) = self.stop_one(&id) {
                eprintln!("ruix-supervisor: {error}");
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    pub fn start(&mut self, id: &str) -> Result<(), SupervisorError> {
        if !self.services.contains_key(id) {
            return Err(SupervisorError::Manifest(format!("unknown service {id}")));
        }
        let mut needed = BTreeSet::from([id.to_string()]);
        let mut changed = true;
        while changed {
            changed = false;
            for (name, service) in &self.services {
                if service.spec.requires.iter().any(|dep| needed.contains(dep)) {
                    changed |= needed.insert(name.clone());
                }
            }
        }
        let initial = self.config.restart_backoff_initial;
        for name in self.order.clone() {
            if needed.contains(&name)
                && !matches!(self.services[&name].state, ServiceState::Running)
            {
                if let Some(dep) = self.services[&name]
                    .spec
                    .requires
                    .iter()
                    .find(|dep| !matches!(self.services[*dep].state, ServiceState::Running))
                {
                    return Err(SupervisorError::Startup {
                        service: name,
                        reason: format!("prerequisite {dep} is not running"),
                    });
                }
                // A manual start grants a fresh restart budget.
                let svc = self.service_mut(&name);
                svc.restart_count = 0;
                svc.backoff = initial;
                self.start_one(&name)?;
            }
        }
        Ok(())
    }

    pub fn stop(&mut self, id: &str) -> Result<(), SupervisorError> {
        if !self.services.contains_key(id) {
            return Err(SupervisorError::Manifest(format!("unknown service {id}")));
        }
        let mut affected = BTreeSet::from([id.to_string()]);
        let mut changed = true;
        while changed {
            changed = false;
            for (name, service) in &self.services {
                if service
                    .spec
                    .requires
                    .iter()
                    .any(|dep| affected.contains(dep))
                {
                    changed |= affected.insert(name.clone());
                }
            }
        }
        let mut first = None;
        for name in self.order.clone().into_iter().rev() {
            if affected.contains(&name)
                && let Err(error) = self.stop_one(&name)
            {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    fn fresh(&self, spec: ServiceSpec, credentials: Credentials) -> RuntimeService {
        RuntimeService {
            spec,
            credentials,
            state: ServiceState::Stopped,
            restart_count: 0,
            failure: None,
            process: None,
            started_at: None,
            next_restart_at: None,
            backoff: self.config.restart_backoff_initial,
        }
    }

    /// Switch the running services to `manifest`'s (`ruix system switch`):
    /// services that are unchanged, and whose prerequisites are unchanged,
    /// keep running; removed and changed services (and every running service
    /// that requires one) are stopped; then every service of the new
    /// manifest that is not running is started in dependency order. If one
    /// fails to start, the services started here are stopped and the
    /// previous services are restored and started again, and the error is
    /// returned.
    pub fn reconfigure(
        &mut self,
        manifest: &SystemManifest,
    ) -> Result<ReconfigureReport, SupervisorError> {
        manifest
            .validate()
            .map_err(|e| SupervisorError::Manifest(e.to_string()))?;
        let new_order = topological_order(&manifest.services)?;
        let mut new_credentials = BTreeMap::new();
        for (id, spec) in &manifest.services {
            new_credentials.insert(
                id.clone(),
                Credentials::of(manifest, spec).map_err(SupervisorError::Manifest)?,
            );
        }
        let old_specs: BTreeMap<String, (ServiceSpec, Credentials)> = self
            .services
            .iter()
            .map(|(id, s)| (id.clone(), (s.spec.clone(), s.credentials.clone())))
            .collect();
        let old_order = self.order.clone();
        // Replaced: removed or changed; affected: those and their dependents.
        let mut affected: BTreeSet<String> = old_specs
            .iter()
            .filter(|(id, (spec, credentials))| {
                manifest.services.get(*id) != Some(spec)
                    || new_credentials.get(*id) != Some(credentials)
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut changed = true;
        while changed {
            changed = false;
            for (id, (spec, _)) in &old_specs {
                if spec.requires.iter().any(|d| affected.contains(d)) {
                    changed |= affected.insert(id.clone());
                }
            }
        }
        let mut report = ReconfigureReport::default();
        for id in old_order.iter().rev() {
            if affected.contains(id) {
                if matches!(self.services[id].state, ServiceState::Stopped) {
                    continue;
                }
                self.stop_one(id)?;
                report.stopped.push(id.clone());
            }
        }
        // Install the new services, keeping the unaffected running ones.
        let mut previous = std::mem::take(&mut self.services);
        for (id, spec) in &manifest.services {
            let service = match previous.remove(id) {
                Some(service) if !affected.contains(id) => service,
                _ => self.fresh(spec.clone(), new_credentials[id].clone()),
            };
            self.services.insert(id.clone(), service);
        }
        self.order = new_order.clone();
        let mut failure = None;
        for id in &new_order {
            if matches!(self.services[id].state, ServiceState::Running) {
                if old_specs.contains_key(id) && !affected.contains(id) {
                    report.kept.push(id.clone());
                }
                continue;
            }
            if let Some(dep) = self.services[id]
                .spec
                .requires
                .iter()
                .find(|dep| !matches!(self.services[*dep].state, ServiceState::Running))
            {
                failure = Some(SupervisorError::Startup {
                    service: id.clone(),
                    reason: format!("prerequisite {dep} is not running"),
                });
                break;
            }
            match self.start_one(id) {
                Ok(()) => report.started.push(id.clone()),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        let Some(error) = failure else {
            self.manifest = manifest.clone();
            return Ok(report);
        };
        // Roll back: stop what this call started, restore the previous
        // services and start the ones it stopped.
        for id in new_order.iter().rev() {
            if report.started.contains(id)
                && let Err(stop_error) = self.stop_one(id)
            {
                eprintln!("ruix-supervisor: rollback: {stop_error}");
            }
        }
        let mut current = std::mem::take(&mut self.services);
        for (id, (spec, credentials)) in &old_specs {
            let service = match current.remove(id) {
                Some(service) if !affected.contains(id) => service,
                _ => self.fresh(spec.clone(), credentials.clone()),
            };
            self.services.insert(id.clone(), service);
        }
        // Anything else still holding a process (a new service that failed
        // during startup has none) is stopped above or never started.
        drop(current);
        self.order = old_order.clone();
        for id in &old_order {
            if report.stopped.contains(id)
                && let Err(start_error) = self.start_one(id)
            {
                eprintln!("ruix-supervisor: rollback: restart {id}: {start_error}");
            }
        }
        Err(error)
    }

    pub fn snapshot(&self) -> StateSnapshot {
        self.services
            .iter()
            .map(|(id, s)| {
                (
                    id.clone(),
                    ServiceSnapshot {
                        state: s.state.clone(),
                        restart_count: s.restart_count,
                        failure: s.failure.clone(),
                        pid: s.process.as_ref().and_then(|p| p.pid()),
                    },
                )
            })
            .collect()
    }
}

fn describe_status(status: Option<ExitStatus>) -> String {
    match status {
        Some(status) => status.to_string(),
        None => "status unavailable".into(),
    }
}

/// After a leader exits, terminate group members it left behind: SIGTERM,
/// a bounded grace period, then SIGKILL. Exited-but-unreaped members keep the
/// group id allocated, so it cannot be reused while this runs.
fn cleanup_group(process: &mut dyn ManagedProcess, grace: Duration) {
    if !process.group_alive() {
        return;
    }
    let _ = process.signal_group(libc::SIGTERM);
    let until = Instant::now() + grace;
    while process.group_alive() && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    if process.group_alive() {
        let _ = process.signal_group(libc::SIGKILL);
    }
}

/// Bind `path` so the socket is mode 0600 before it becomes reachable: the
/// socket is bound inside a fresh 0700 directory, chmodded, then renamed into
/// place. An existing non-socket at `path` is never replaced.
fn bind_private_socket(path: &Path) -> io::Result<UnixListener> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "socket path has no name"))?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path)?,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("refusing to replace non-socket {}", path.display()),
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let private = parent.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::DirBuilder::new().mode(0o700).create(&private)?;
    let staged = private.join("sock");
    let result = (|| {
        let listener = UnixListener::bind(&staged)?;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o600))?;
        fs::rename(&staged, path)?;
        Ok(listener)
    })();
    let _ = fs::remove_file(&staged);
    let _ = fs::remove_dir(&private);
    result
}

/// Serve the mode-0600 Unix control socket. Each connection carries one
/// newline-terminated command: `status`, `start <name>`, `stop <name>`,
/// `restart <name>`, `action <name> <action>`, `reload <manifest>`,
/// `poweroff`, `reboot`, `halt` or `suspend`.
/// Only returns on a bind failure; accept errors are logged and retried.
pub fn serve_control<S: ProcessSpawner + 'static>(
    path: impl AsRef<Path>,
    supervisor: Arc<Mutex<Supervisor<S>>>,
) -> io::Result<()> {
    let listener = bind_private_socket(path.as_ref())?;
    loop {
        match listener.accept() {
            Ok((stream, _)) => handle_control(stream, &supervisor),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                eprintln!("ruix-supervisor: control accept: {e}");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn authorize_peer(stream: &UnixStream) -> Result<(), String> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "cannot read peer credentials: {}",
            io::Error::last_os_error()
        ));
    }
    let euid = unsafe { libc::geteuid() };
    if cred.uid == 0 || cred.uid == euid {
        Ok(())
    } else {
        Err(format!("peer uid {} is not authorized", cred.uid))
    }
}

fn read_command(stream: &UnixStream) -> Result<String, String> {
    let mut buf = Vec::new();
    BufReader::new(stream.take(MAX_CONTROL_LINE as u64))
        .read_until(b'\n', &mut buf)
        .map_err(|e| e.to_string())?;
    if buf.last() != Some(&b'\n') && buf.len() >= MAX_CONTROL_LINE {
        return Err("command too long".into());
    }
    String::from_utf8(buf).map_err(|_| "command is not UTF-8".to_string())
}

fn handle_control<S: ProcessSpawner>(
    mut stream: UnixStream,
    supervisor: &Arc<Mutex<Supervisor<S>>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let result = authorize_peer(&stream)
        .and_then(|_| read_command(&stream))
        .and_then(|line| {
            let command = line.trim_end_matches(['\r', '\n']);
            let mut parts = command.split_whitespace();
            let verb = parts.next().unwrap_or("");
            let arg = parts.next();
            let arg2 = parts.next();
            if parts.next().is_some() || (arg2.is_some() && verb != "action") {
                return Err("malformed command".into());
            }
            match (verb, arg) {
                ("poweroff", None) | ("reboot", None) | ("halt", None) => {
                    system::request(match verb {
                        "poweroff" => system::Halt::PowerOff,
                        "reboot" => system::Halt::Reboot,
                        _ => system::Halt::Halt,
                    });
                    return Ok("ok\n".into());
                }
                ("suspend", None) => {
                    return system::suspend()
                        .map(|_| "ok resumed\n".into())
                        .map_err(|e| format!("suspend: {e}"));
                }
                _ => {}
            }
            let mut sup = supervisor.lock().unwrap_or_else(|e| e.into_inner());
            match (verb, arg) {
                ("restart", Some(name)) => sup
                    .restart(name)
                    .map(|_| "ok\n".into())
                    .map_err(|e| e.to_string()),
                ("action", Some(name)) => {
                    let action = arg2.ok_or("usage: action <service> <name>")?;
                    sup.run_action(name, action).map_err(|e| e.to_string())
                }
                ("status", None) => {
                    let snapshot = sup.snapshot();
                    let rows = snapshot
                        .iter()
                        .map(|(name, s)| {
                            format!(
                                "{name} {:?} restarts={} failure={}",
                                s.state,
                                s.restart_count,
                                s.failure.as_deref().unwrap_or("-")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    Ok(format!("{rows}\n"))
                }
                ("start", Some(name)) => sup
                    .start(name)
                    .map(|_| "ok\n".into())
                    .map_err(|e| e.to_string()),
                ("stop", Some(name)) => sup
                    .stop(name)
                    .map(|_| "ok\n".into())
                    .map_err(|e| e.to_string()),
                // Switch to the services of another manifest (`ruix system
                // switch`). Only root can reach the socket (mode 0600).
                ("reload", Some(path)) => {
                    let manifest = fs::read(path)
                        .map_err(|e| format!("read {path}: {e}"))
                        .and_then(|bytes| {
                            serde_json::from_slice::<SystemManifest>(&bytes)
                                .map_err(|e| format!("decode {path}: {e}"))
                        })?;
                    manifest.validate().map_err(|e| e.to_string())?;
                    let root = sup.static_root.clone();
                    for error in apply_manifest_files(&root, &manifest) {
                        eprintln!("ruix-supervisor: reload: {error}");
                    }
                    let log = sup.log_root.join("activation.log");
                    for error in system::activate(&root, &manifest, &log) {
                        eprintln!("ruix-supervisor: reload: {error}");
                    }
                    if std::process::id() == 1 {
                        system_log::configure(manifest.system_log);
                    }
                    let report = sup.reconfigure(&manifest).map_err(|e| e.to_string())?;
                    Ok(format!(
                        "ok kept={} stopped={} started={}\n",
                        report.kept.join(","),
                        report.stopped.join(","),
                        report.started.join(",")
                    ))
                }
                _ => Err("malformed command".into()),
            }
        });
    let response = result.unwrap_or_else(|e| format!("error: {e}\n"));
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.shutdown(std::net::Shutdown::Write);
    // Drain (bounded) unread input so closing does not reset the connection
    // before the client reads the response.
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = io::copy(&mut (&stream).take(1 << 20), &mut io::sink());
}

/// Small synchronous client used by `ruix ctl` and tests.
pub fn control(socket: impl AsRef<Path>, command: &str) -> io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(command.trim_end().as_bytes())?;
    stream.write_all(b"\n")?;
    let mut response = String::new();
    BufReader::new(stream).read_to_string(&mut response)?;
    Ok(response)
}

/// Write every manifest static file under `root`. Paths are absolute in the
/// root filesystem (`/etc/hosts` is written to `<root>/etc/hosts`). Returns
/// one message per file that could not be written; other files are still
/// written.
pub fn apply_static_files(root: &Path, files: &BTreeMap<String, String>) -> Vec<String> {
    apply_static_files_with_modes(root, files, &BTreeMap::new())
}

/// A manifest's static files, with their modes.
pub fn apply_manifest_files(root: &Path, manifest: &SystemManifest) -> Vec<String> {
    apply_static_files_with_modes(root, &manifest.static_files, &manifest.static_file_modes)
}

fn apply_static_files_with_modes(
    root: &Path,
    files: &BTreeMap<String, String>,
    modes: &BTreeMap<String, u32>,
) -> Vec<String> {
    files
        .iter()
        .filter_map(|(path, contents)| {
            let mode = modes.get(path).copied().unwrap_or(0o644);
            write_static_file_mode(root, path, contents.as_bytes(), mode)
                .err()
                .map(|e| format!("static file {path}: {e}"))
        })
        .collect()
}

fn cstring(name: &std::ffi::OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

fn openat_dir(dir: &OwnedFd, name: &CString) -> io::Result<OwnedFd> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

/// Atomically write one static file without following symlinks in any path
/// component: directories are walked with `openat(O_NOFOLLOW|O_DIRECTORY)`,
/// contents go to a fresh temporary file that is fsynced and renamed over the
/// target. A symlink at the final name is replaced, never followed.
pub fn write_static_file(root: &Path, path: &str, contents: &[u8]) -> io::Result<()> {
    write_static_file_mode(root, path, contents, 0o644)
}

/// [`write_static_file`] with a file mode.
pub fn write_static_file_mode(
    root: &Path,
    path: &str,
    contents: &[u8],
    mode: u32,
) -> io::Result<()> {
    let invalid = |msg: String| io::Error::new(io::ErrorKind::InvalidInput, msg);
    let relative = Path::new(
        path.strip_prefix('/')
            .ok_or_else(|| invalid(format!("not absolute: {path}")))?,
    );
    let mut components = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name.to_os_string()),
            _ => return Err(invalid(format!("unsafe path: {path}"))),
        }
    }
    let Some(file_name) = components.pop() else {
        return Err(invalid(format!("empty path: {path}")));
    };
    let root_c = cstring(root.as_os_str())?;
    let fd = unsafe {
        libc::open(
            root_c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut dir = unsafe { OwnedFd::from_raw_fd(fd) };
    for component in &components {
        let name = cstring(component)?;
        dir = match openat_dir(&dir, &name) {
            Ok(next) => next,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o755) } != 0 {
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() != Some(libc::EEXIST) {
                        return Err(error);
                    }
                }
                openat_dir(&dir, &name)?
            }
            Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP) | Some(libc::ENOTDIR)) => {
                return Err(invalid(format!(
                    "{} is a symlink or not a directory",
                    component.to_string_lossy()
                )));
            }
            Err(e) => return Err(e),
        };
    }
    let target = cstring(&file_name)?;
    let temp = CString::new(format!(
        ".{}.ruix-tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
    .map_err(|_| invalid("temporary name contains NUL".into()))?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            temp.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o644 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let written = (|| {
        file.write_all(contents)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.sync_all()
    })();
    drop(file);
    let renamed = written.and_then(|_| {
        if unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                temp.as_ptr(),
                dir.as_raw_fd(),
                target.as_ptr(),
            )
        } != 0
        {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    });
    if let Err(error) = renamed {
        unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), 0) };
        return Err(error);
    }
    unsafe { libc::fsync(dir.as_raw_fd()) };
    Ok(())
}

fn topological_order(
    services: &BTreeMap<String, ServiceSpec>,
) -> Result<Vec<String>, SupervisorError> {
    fn visit(
        id: &str,
        services: &BTreeMap<String, ServiceSpec>,
        temporary: &mut BTreeSet<String>,
        permanent: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) -> Result<(), SupervisorError> {
        if permanent.contains(id) {
            return Ok(());
        }
        if !temporary.insert(id.to_string()) {
            return Err(SupervisorError::Cycle);
        }
        for dep in &services[id].requires {
            visit(dep, services, temporary, permanent, out)?;
        }
        temporary.remove(id);
        permanent.insert(id.to_string());
        out.push(id.to_string());
        Ok(())
    }
    let (mut temporary, mut permanent, mut out) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    for id in services.keys() {
        visit(id, services, &mut temporary, &mut permanent, &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
